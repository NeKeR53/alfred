// API d'Alfred autour de llama.cpp et libmtmd (voir vl.h). Gabarit de conversation de Qwen2.5-VL (ChatML) écrit ici :
// sans llama-common, et le même que celui du modèle. Le lecteur (`vr_*`) prend les sorties des couches par le rappel
// d'évaluation de llama.cpp (`cb_eval`), sous leur nom de graphe `l_out-<couche>`.
#define VL_BUILD
#include "vl.h"

#include <cstdlib>
#include <cstring>
#include <string>
#include <vector>

#include "ggml-backend.h"
#include "llama.h"
#include "mtmd.h"
#include "mtmd-helper.h"

namespace {

thread_local std::string last_error;

void fail(const std::string & message) { last_error = message; }

void quiet_log(enum ggml_log_level level, const char * text, void *) {
    // Seules les erreurs passent, sur la sortie d'erreur (Alfred la jette) : la sortie standard porte le protocole.
    if (level == GGML_LOG_LEVEL_ERROR) {
        fputs(text, stderr);
    }
}

struct Vl {
    llama_model *      model   = nullptr;
    llama_context *    ctx     = nullptr;
    mtmd_context *     mtmd    = nullptr;
    const llama_vocab * vocab  = nullptr;
    std::string        device;
    int                n_ctx   = 0;
    int                n_batch = 0;

    ~Vl() {
        if (mtmd) mtmd_free(mtmd);
        if (ctx) llama_free(ctx);
        if (model) llama_model_free(model);
    }
};

std::string gpu_name() {
    for (size_t i = 0; i < ggml_backend_dev_count(); i++) {
        ggml_backend_dev_t dev = ggml_backend_dev_get(i);
        auto type = ggml_backend_dev_type(dev);
        if (type == GGML_BACKEND_DEVICE_TYPE_GPU || type == GGML_BACKEND_DEVICE_TYPE_IGPU) {
            return ggml_backend_dev_name(dev);
        }
    }
    return "";
}

// Un jeton de texte à la position `pos`, logits demandés.
bool decode_token(Vl & vl, llama_batch_ext * batch, llama_token token, llama_pos pos) {
    llama_batch_ext_clear(batch);
    int32_t idx = llama_batch_ext_add_token(batch, 0, token);
    if (idx < 0) return false;
    llama_batch_ext_set_pos(batch, idx, &pos);
    llama_batch_ext_set_output_logits(batch, idx, true);
    return llama_process(vl.ctx, LLAMA_PROCESS_TYPE_DECODE, batch) == 0;
}

// Le lecteur : modèle, contexte, et les couches à copier pendant une lecture.
struct Vr {
    llama_model *       model = nullptr;
    llama_context *     ctx   = nullptr;
    const llama_vocab * vocab = nullptr;
    std::string         device;
    int                 n_ctx   = 0;
    int                 n_batch = 0;
    int                 n_embd  = 0;

    // Lecture en cours : le nom de graphe de chaque couche voulue, sa sortie, et combien de jetons y sont déjà copiés.
    bool                     reading = false;
    std::vector<std::string> names;
    std::vector<float *>     targets;
    std::vector<int>         filled;
    int                      n_tokens = 0;
    bool                     broken   = false;

    ~Vr() {
        if (ctx) llama_free(ctx);
        if (model) llama_model_free(model);
    }
};

// Rappel de llama.cpp : demande (`ask`) puis remise de chaque tenseur calculé. Seules les sorties des couches voulues
// sont demandées ; elles arrivent un morceau de lecture (ubatch) après l'autre, dans l'ordre des jetons.
bool vr_observe(struct ggml_tensor * t, bool ask, void * user) {
    auto & vr = *static_cast<Vr *>(user);
    if (!vr.reading) return ask ? false : true;
    const char * name = ggml_get_name(t);
    size_t which = vr.names.size();
    for (size_t i = 0; i < vr.names.size(); i++) {
        if (vr.names[i] == name) { which = i; break; }
    }
    if (ask) return which < vr.names.size();
    if (which == vr.names.size()) return true;
    const int64_t rows = t->ne[1];
    if (t->type != GGML_TYPE_F32 || t->ne[0] != vr.n_embd || t->ne[2] != 1 || t->ne[3] != 1 ||
        vr.filled[which] + rows > vr.n_tokens || !ggml_is_contiguous(t)) {
        vr.broken = true;
        return true;
    }
    float * into = vr.targets[which] + (size_t) vr.filled[which] * (size_t) vr.n_embd;
    if (ggml_backend_buffer_is_host(t->buffer)) {
        std::memcpy(into, t->data, ggml_nbytes(t));
    } else {
        ggml_backend_tensor_get(t, into, 0, ggml_nbytes(t));
    }
    vr.filled[which] += (int) rows;
    return true;
}

} // namespace

extern "C" {

int vl_abi_version(void) { return VL_ABI_VERSION; }

const char * vl_last_error(void) { return last_error.c_str(); }

void * vl_init(const char * model_path, const char * mmproj_path, bool cpu_only, int n_threads, int n_ctx,
               int image_max_tokens) {
    static bool started = false;
    if (!started) {
        llama_log_set(quiet_log, nullptr);
        mtmd_helper_log_set(quiet_log, nullptr);
        llama_backend_init();
        started = true;
    }
    auto * vl = new Vl();
    std::string gpu = cpu_only ? "" : gpu_name();
    vl->device = gpu.empty() ? "CPU" : gpu;

    llama_model_params mp = llama_model_default_params();
    mp.n_gpu_layers = gpu.empty() ? 0 : -1;
    vl->model = llama_model_load_from_file(model_path, mp);
    if (!vl->model) {
        fail("le modèle de langue n'a pas pu être chargé");
        delete vl;
        return nullptr;
    }
    vl->vocab = llama_model_get_vocab(vl->model);

    llama_context_params cp = llama_context_default_params();
    cp.n_ctx = n_ctx > 0 ? n_ctx : 4096;
    cp.n_batch = 1024;
    cp.n_ubatch = 1024;
    cp.n_threads = n_threads;
    cp.n_threads_batch = n_threads;
    cp.no_perf = true;
    if (gpu.empty()) cp.offload_kqv = false;
    vl->ctx = llama_init_from_model(vl->model, cp);
    if (!vl->ctx) {
        fail("le contexte du modèle n'a pas pu être créé (mémoire ?)");
        delete vl;
        return nullptr;
    }
    vl->n_ctx = (int) cp.n_ctx;
    vl->n_batch = (int) cp.n_batch;

    mtmd_context_params mparams = mtmd_context_params_default();
    mparams.use_gpu = !gpu.empty();
    mparams.n_threads = n_threads;
    mparams.print_timings = false;
    mparams.warmup = false;
    if (image_max_tokens > 0) mparams.image_max_tokens = image_max_tokens;
    vl->mtmd = mtmd_init_from_file(mmproj_path, vl->model, mparams);
    if (!vl->mtmd) {
        fail("le projecteur d'images (mmproj) n'a pas pu être chargé");
        delete vl;
        return nullptr;
    }
    if (!mtmd_support_vision(vl->mtmd)) {
        fail("ce modèle ne lit pas les images");
        delete vl;
        return nullptr;
    }
    return vl;
}

const char * vl_device(const void * vl) { return static_cast<const Vl *>(vl)->device.c_str(); }

char * vl_ask(void * handle, const uint8_t * rgb, uint32_t width, uint32_t height, const char * system,
              const char * question, int max_tokens, int * n_image_tokens, int * n_answer_tokens) {
    auto & vl = *static_cast<Vl *>(handle);
    llama_memory_clear(llama_get_memory(vl.ctx), true);

    std::string prompt;
    prompt += "<|im_start|>system\n";
    prompt += (system && *system) ? system : "You are a helpful assistant.";
    prompt += "<|im_end|>\n<|im_start|>user\n";
    prompt += mtmd_default_marker();
    prompt += question ? question : "";
    prompt += "<|im_end|>\n<|im_start|>assistant\n";

    mtmd_bitmap * bitmap = mtmd_bitmap_init(width, height, rgb);
    if (!bitmap) {
        fail("image invalide");
        return nullptr;
    }
    mtmd_input_chunks * chunks = mtmd_input_chunks_init();
    mtmd_input_text text = { prompt.c_str(), prompt.size(), /* add_special */ true, /* parse_special */ true };
    const mtmd_bitmap * bitmaps[] = { bitmap };
    int32_t tokenized = mtmd_tokenize(vl.mtmd, chunks, &text, bitmaps, 1);
    mtmd_bitmap_free(bitmap);
    if (tokenized != 0) {
        mtmd_input_chunks_free(chunks);
        fail("l'image n'a pas pu être préparée");
        return nullptr;
    }
    if (n_image_tokens) {
        int count = 0;
        for (size_t i = 0; i < mtmd_input_chunks_size(chunks); i++) {
            auto * chunk = mtmd_input_chunks_get(chunks, i);
            if (mtmd_input_chunk_get_type(chunk) == MTMD_INPUT_CHUNK_TYPE_IMAGE) count += (int) mtmd_input_chunk_get_n_tokens(chunk);
        }
        *n_image_tokens = count;
    }
    if ((int) mtmd_helper_get_n_tokens(chunks) + max_tokens > vl.n_ctx) {
        mtmd_input_chunks_free(chunks);
        fail("l'image et la question dépassent le contexte du modèle");
        return nullptr;
    }
    llama_pos n_past = 0;
    int32_t evaluated = mtmd_helper_eval_chunks(vl.mtmd, vl.ctx, chunks, 0, 0, vl.n_batch, true, &n_past);
    mtmd_input_chunks_free(chunks);
    if (evaluated != 0) {
        fail("le calcul sur l'image a échoué");
        return nullptr;
    }

    // Réponse sans hasard : la même image donne la même description. Une légère pénalité évite les boucles.
    llama_sampler * sampler = llama_sampler_chain_init(llama_sampler_chain_default_params());
    llama_sampler_chain_add(sampler, llama_sampler_init_penalties(llama_vocab_n_tokens(vl.vocab), 64, 1.05f, 0.0f, 0.0f));
    llama_sampler_chain_add(sampler, llama_sampler_init_greedy());
    llama_batch_ext * batch = llama_batch_ext_init(vl.ctx);

    std::string answer;
    int generated = 0;
    bool ok = true;
    char piece[256];
    for (; generated < max_tokens; generated++) {
        llama_token token = llama_sampler_sample(sampler, vl.ctx, -1);
        llama_sampler_accept(sampler, token);
        if (llama_vocab_is_eog(vl.vocab, token)) break;
        int n = llama_token_to_piece(vl.vocab, token, piece, sizeof(piece), 0, false);
        if (n > 0) answer.append(piece, (size_t) n);
        if (!decode_token(vl, batch, token, n_past++)) {
            ok = false;
            break;
        }
    }
    llama_batch_ext_free(batch);
    llama_sampler_free(sampler);
    if (n_answer_tokens) *n_answer_tokens = generated;
    if (!ok) {
        fail("le calcul de la réponse a échoué");
        return nullptr;
    }
    char * out = static_cast<char *>(std::malloc(answer.size() + 1));
    std::memcpy(out, answer.c_str(), answer.size() + 1);
    return out;
}

void vl_string_free(char * text) { std::free(text); }

void vl_free(void * vl) { delete static_cast<Vl *>(vl); }

// `embed` : un modèle d'empreintes, sinon le lecteur.
static void * vr_open(const char * model_path, bool cpu_only, int n_threads, int n_ctx, bool embed) {
    static bool started = false;
    if (!started) {
        llama_log_set(quiet_log, nullptr);
        llama_backend_init();
        started = true;
    }
    auto * vr = new Vr();
    std::string gpu = cpu_only ? "" : gpu_name();
    vr->device = gpu.empty() ? "CPU" : gpu;

    llama_model_params mp = llama_model_default_params();
    mp.n_gpu_layers = gpu.empty() ? 0 : -1;
    vr->model = llama_model_load_from_file(model_path, mp);
    if (!vr->model) {
        fail("le modèle de lecture n'a pas pu être chargé");
        delete vr;
        return nullptr;
    }
    vr->vocab = llama_model_get_vocab(vr->model);
    vr->n_embd = llama_model_n_embd(vr->model);

    llama_context_params cp = llama_context_default_params();
    cp.n_ctx = n_ctx > 0 ? n_ctx : 2048;
    // Une lecture tient d'ordinaire en un seul morceau : le modèle lit tout le texte d'un coup.
    cp.n_batch = cp.n_ctx;
    cp.n_ubatch = cp.n_ctx < 1024 ? cp.n_ctx : 1024;
    cp.n_seq_max = 1;
    cp.n_threads = n_threads;
    cp.n_threads_batch = n_threads;
    cp.no_perf = true;
    if (embed) {
        // Le modèle regarde chaque texte en entier : un calcul ne se coupe pas.
        cp.n_ubatch = cp.n_batch;
        cp.n_seq_max = VR_MAX_TEXTS;
        cp.kv_unified = true;
        cp.embeddings = true;
    } else {
        cp.cb_eval = vr_observe;
        cp.cb_eval_user_data = vr;
    }
    if (gpu.empty()) cp.offload_kqv = false;
    vr->ctx = llama_init_from_model(vr->model, cp);
    if (!vr->ctx) {
        fail("le contexte du modèle de lecture n'a pas pu être créé (mémoire ?)");
        delete vr;
        return nullptr;
    }
    vr->n_ctx = (int) cp.n_ctx;
    vr->n_batch = (int) cp.n_batch;
    return vr;
}

void * vr_init(const char * model_path, bool cpu_only, int n_threads, int n_ctx) {
    return vr_open(model_path, cpu_only, n_threads, n_ctx, false);
}

void * vr_init_embed(const char * model_path, bool cpu_only, int n_threads, int n_batch) {
    void * vr = vr_open(model_path, cpu_only, n_threads, n_batch, true);
    if (vr && llama_pooling_type(static_cast<Vr *>(vr)->ctx) == LLAMA_POOLING_TYPE_NONE) {
        fail("ce modèle ne rend pas d'empreinte de texte");
        vr_free(vr);
        return nullptr;
    }
    return vr;
}

int vr_embed(void * handle, const int32_t * tokens, const int32_t * lengths, int n_texts, float * out) {
    auto & vr = *static_cast<Vr *>(handle);
    int total = 0;
    bool ok = n_texts > 0 && n_texts <= VR_MAX_TEXTS;
    for (int i = 0; ok && i < n_texts; i++) {
        ok = lengths[i] > 0 && lengths[i] <= vr.n_batch - total;
        total += lengths[i];
    }
    if (!ok) {
        fail("textes vides, trop nombreux ou trop longs pour un calcul");
        return -1;
    }
    // Sans objet pour un modèle sans mémoire (il n'en a pas).
    if (llama_memory_t memory = llama_get_memory(vr.ctx)) llama_memory_clear(memory, true);
    llama_batch_ext * batch = llama_batch_ext_init(vr.ctx);
    for (int text = 0, at = 0; ok && text < n_texts; text++) {
        for (llama_pos pos = 0; pos < lengths[text]; pos++, at++) {
            int32_t idx = llama_batch_ext_add_token(batch, text, tokens[at]);
            if (idx < 0) { ok = false; break; }
            llama_batch_ext_set_pos(batch, idx, &pos);
            llama_batch_ext_set_output_logits(batch, idx, true);
        }
    }
    if (ok) ok = llama_process(vr.ctx, LLAMA_PROCESS_TYPE_ENCODE, batch) == 0;
    llama_batch_ext_free(batch);
    for (int text = 0; ok && text < n_texts; text++) {
        const float * vector = llama_get_embeddings_seq(vr.ctx, text);
        if (!vector) { ok = false; break; }
        std::memcpy(out + (size_t) text * (size_t) vr.n_embd, vector, (size_t) vr.n_embd * sizeof(float));
    }
    if (!ok) {
        fail("le calcul des empreintes a échoué");
        return -1;
    }
    return 0;
}

const char * vr_device(const void * vr) { return static_cast<const Vr *>(vr)->device.c_str(); }
int vr_n_embd(const void * vr) { return static_cast<const Vr *>(vr)->n_embd; }
int vr_n_layer(const void * vr) { return llama_model_n_layer(static_cast<const Vr *>(vr)->model); }
int vr_n_ctx(const void * vr) { return static_cast<const Vr *>(vr)->n_ctx; }

int vr_tokenize(const void * handle, const char * text, int text_len, bool add_special, int32_t * tokens, int max_tokens) {
    const auto & vr = *static_cast<const Vr *>(handle);
    return llama_tokenize(vr.vocab, text, text_len, tokens, max_tokens, add_special, /* parse_special */ false);
}

int vr_read(void * handle, const int32_t * tokens, int n_tokens, const int32_t * layers, int n_layers, float * out) {
    auto & vr = *static_cast<Vr *>(handle);
    if (n_tokens <= 0 || n_tokens > vr.n_ctx) {
        fail("texte vide ou plus long que le contexte du lecteur");
        return -1;
    }
    const int n_layer = llama_model_n_layer(vr.model);
    vr.names.clear();
    vr.targets.clear();
    vr.filled.assign((size_t) n_layers, 0);
    for (int i = 0; i < n_layers; i++) {
        if (layers[i] < 0 || layers[i] >= n_layer) {
            fail("couche hors du modèle");
            return -1;
        }
        vr.names.push_back("l_out-" + std::to_string(layers[i]));
        vr.targets.push_back(out + (size_t) i * (size_t) n_tokens * (size_t) vr.n_embd);
    }
    vr.n_tokens = n_tokens;
    vr.broken = false;
    llama_memory_clear(llama_get_memory(vr.ctx), true);
    llama_batch_ext * batch = llama_batch_ext_init(vr.ctx);
    vr.reading = true;
    bool ok = true;
    for (int start = 0; start < n_tokens && ok; start += vr.n_batch) {
        const int end = start + vr.n_batch < n_tokens ? start + vr.n_batch : n_tokens;
        llama_batch_ext_clear(batch);
        for (int i = start; i < end; i++) {
            int32_t idx = llama_batch_ext_add_token(batch, 0, tokens[i]);
            if (idx < 0) { ok = false; break; }
            llama_pos pos = i;
            llama_batch_ext_set_pos(batch, idx, &pos);
            // Une sortie au moins : la dernière ; les couches voulues sont calculées pour tous les jetons.
            if (i == end - 1) llama_batch_ext_set_output_logits(batch, idx, true);
        }
        if (ok) ok = llama_process(vr.ctx, LLAMA_PROCESS_TYPE_DECODE, batch) == 0;
    }
    vr.reading = false;
    llama_batch_ext_free(batch);
    if (!ok) {
        fail("la lecture du texte a échoué");
        return -1;
    }
    if (vr.broken) {
        fail("sortie de couche inattendue (type ou taille)");
        return -1;
    }
    for (int i = 0; i < n_layers; i++) {
        if (vr.filled[(size_t) i] != n_tokens) {
            fail("une couche demandée n'a pas été vue pendant la lecture");
            return -1;
        }
    }
    return 0;
}

void vr_free(void * vr) { delete static_cast<Vr *>(vr); }

} // extern "C"
