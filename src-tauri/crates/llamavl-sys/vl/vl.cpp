// API d'Alfred autour de llama.cpp et libmtmd (voir vl.h). Gabarit de conversation de Qwen2.5-VL (ChatML) écrit ici :
// sans llama-common, et le même que celui du modèle.
#define VL_BUILD
#include "vl.h"

#include <cstdlib>
#include <cstring>
#include <string>
#include <vector>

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

} // extern "C"
