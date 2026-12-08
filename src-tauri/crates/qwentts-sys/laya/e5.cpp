// Encodeur de texte de la recherche par le sens (BERT, XLM-RoBERTa : bge-m3, e5), calculé avec ggml. Mêmes opérations
// que les modèles de candle (`module_semantic.rs`). Les jetons et leurs plongements restent en Rust.
//
// Par lots : les textes d'un lot sont mis bout à bout en une seule suite, et un masque empêche chaque texte de voir
// les autres. Pas de remplissage ; la carte graphique calcule tout le lot d'un coup.

#include "common.h"

struct e5_config {
    int32_t width, heads, mlp, layers, positions;
    float   eps;
    // Types de segment du modèle (2 pour BERT, 1 pour XLM-RoBERTa).
    int32_t token_types;
    // Position du premier jeton : 0 pour BERT, `pad_token_id + 1` pour XLM-RoBERTa.
    int32_t position_offset;
    // 1 : le vecteur est celui du premier jeton (bge-m3) ; 0 : la moyenne des jetons (e5).
    int32_t cls;
    // 1 : matrices en demi-précision sur la carte (moitié de la mémoire).
    int32_t half;
};

namespace {

thread_local std::string last_error;

struct model : alfred_network {
    e5_config config{};
};

void declare_weights(model & m) {
    const e5_config & c      = m.config;
    const ggml_type   matrix = c.half ? GGML_TYPE_F16 : GGML_TYPE_F32;
    auto              mat    = [&](const std::string & name, int64_t in, int64_t out) {
        m.add(name + ".weight", matrix, in, out);
        m.add(name + ".bias", GGML_TYPE_F32, out);
    };
    auto norm = [&](const std::string & name) {
        m.add(name + ".weight", GGML_TYPE_F32, c.width);
        m.add(name + ".bias", GGML_TYPE_F32, c.width);
    };
    m.add("embeddings.position_embeddings.weight", GGML_TYPE_F32, c.width, c.positions);
    m.add("embeddings.token_type_embeddings.weight", GGML_TYPE_F32, c.width, c.token_types);
    norm("embeddings.LayerNorm");
    for (int i = 0; i < c.layers; i++) {
        const std::string p = "encoder.layer." + std::to_string(i);
        mat(p + ".attention.self.query", c.width, c.width);
        mat(p + ".attention.self.key", c.width, c.width);
        mat(p + ".attention.self.value", c.width, c.width);
        mat(p + ".attention.output.dense", c.width, c.width);
        norm(p + ".attention.output.LayerNorm");
        mat(p + ".intermediate.dense", c.width, c.mlp);
        mat(p + ".output.dense", c.mlp, c.width);
        norm(p + ".output.LayerNorm");
    }
}

}  // namespace

ALFRED_API const char * e5_last_error() { return last_error.c_str(); }

ALFRED_API void e5_free(void * handle) { delete static_cast<model *>(handle); }

ALFRED_API const char * e5_device(const void * handle) { return static_cast<const model *>(handle)->device(); }

ALFRED_API void * e5_init(const e5_config * config, bool cpu_only, int threads, alfred_weight_cb weight, void * data) {
    model * m = nullptr;
    try {
        m         = new model();
        m->config = *config;
        m->open(cpu_only, threads, (size_t) (config->layers * 16 + 16));
        declare_weights(*m);
        m->fill(weight, data);
        return m;
    } catch (const std::exception & error) {
        last_error = error.what();
        delete m;
        return nullptr;
    }
}

// Vecteurs normalisés de `count` textes. `embeddings` : les plongements de leurs jetons, bout à bout (somme des
// `lengths` × largeur) ; `out` : count × largeur.
ALFRED_API bool e5_run(void * handle, const float * embeddings, const int32_t * lengths, int count, float * out) {
    try {
        model &           m      = *static_cast<model *>(handle);
        const e5_config & c      = m.config;
        int               length = 0;
        for (int t = 0; t < count; t++) {
            if (lengths[t] <= 0 || lengths[t] + c.position_offset > c.positions) {
                throw std::runtime_error("texte invalide");
            }
            length += lengths[t];
        }
        ggml_context_ptr own       = m.graph_context();
        ggml_context *   ctx       = own.get();
        ggml_tensor *    embedded  = ggml_new_tensor_2d(ctx, GGML_TYPE_F32, c.width, length);
        ggml_tensor *    positions = ggml_new_tensor_1d(ctx, GGML_TYPE_I32, length);
        ggml_tensor *    kind      = ggml_new_tensor_1d(ctx, GGML_TYPE_I32, 1);
        ggml_tensor *    mask      = count > 1 ? ggml_new_tensor_2d(ctx, GGML_TYPE_F32, length, length) : nullptr;
        for (ggml_tensor * input : { embedded, positions, kind, mask }) {
            if (input) {
                ggml_set_input(input);
            }
        }
        ggml_tensor * h = ggml_add(ctx, embedded, ggml_get_rows(ctx, m.get("embeddings.position_embeddings.weight"), positions));
        h               = ggml_add(ctx, h, ggml_get_rows(ctx, m.get("embeddings.token_type_embeddings.weight"), kind));
        h               = m.norm(ctx, h, "embeddings.LayerNorm", c.eps, true);
        for (int i = 0; i < c.layers; i++) {
            const std::string p     = "encoder.layer." + std::to_string(i);
            auto              dense = [&](ggml_tensor * x, const std::string & name) { return m.linear(ctx, x, p + name + ".weight", p + name + ".bias"); };
            ggml_tensor *     a     = alfred_attention(ctx, dense(h, ".attention.self.query"), dense(h, ".attention.self.key"),
                                                       dense(h, ".attention.self.value"), c.heads, nullptr, 0, mask);
            h = m.norm(ctx, ggml_add(ctx, dense(a, ".attention.output.dense"), h), p + ".attention.output.LayerNorm", c.eps, true);
            ggml_tensor * hidden = ggml_gelu_erf(ctx, dense(h, ".intermediate.dense"));
            h = m.norm(ctx, ggml_add(ctx, dense(hidden, ".output.dense"), h), p + ".output.LayerNorm", c.eps, true);
        }
        ggml_cgraph *        graph = m.allocate(ctx, h);
        std::vector<int32_t> order((size_t) length);
        std::vector<float>   blocks(mask ? (size_t) length * length : 0, -INFINITY);
        for (int t = 0, start = 0; t < count; start += lengths[t++]) {
            for (int i = 0; i < lengths[t]; i++) {
                order[(size_t) (start + i)] = c.position_offset + i;
                if (mask) {
                    std::fill_n(blocks.begin() + (ptrdiff_t) ((size_t) (start + i) * length + start), lengths[t], 0.0f);
                }
            }
        }
        const int32_t zero = 0;
        ggml_backend_tensor_set(embedded, embeddings, 0, ggml_nbytes(embedded));
        ggml_backend_tensor_set(positions, order.data(), 0, ggml_nbytes(positions));
        ggml_backend_tensor_set(kind, &zero, 0, sizeof(zero));
        if (mask) {
            ggml_backend_tensor_set(mask, blocks.data(), 0, ggml_nbytes(mask));
        }
        m.compute(graph);
        std::vector<float> rows((size_t) length * c.width);
        ggml_backend_tensor_get(h, rows.data(), 0, rows.size() * sizeof(float));
        for (int t = 0, start = 0; t < count; start += lengths[t++]) {
            float *  vector = out + (size_t) t * c.width;
            const int used  = c.cls ? 1 : lengths[t];
            double   squared = 0;
            for (int d = 0; d < c.width; d++) {
                double sum = 0;
                for (int i = 0; i < used; i++) {
                    sum += rows[(size_t) (start + i) * c.width + d];
                }
                vector[d] = (float) (sum / used);
                squared += (double) vector[d] * vector[d];
            }
            const double size = std::sqrt(squared);
            if (!std::isfinite(size) || size == 0) {
                throw std::runtime_error("résultat invalide");
            }
            for (int d = 0; d < c.width; d++) {
                vector[d] = (float) (vector[d] / size);
            }
        }
        return true;
    } catch (const std::exception & error) {
        last_error = error.what();
        return false;
    }
}
