// Laya (mmBERT-base, une variante de ModernBERT, et sa tête de décision), calculé avec ggml : Vulkan, Metal ou
// processeur. Mêmes opérations que `decisions.rs` (candle). Les jetons et les plongements restent en Rust.

#include "common.h"

struct laya_config {
    int32_t width, heads, mlp, layers, head_layers, head_mlp, window;
    float   eps, theta_full, theta_sliding;
    // Un octet par couche : 1 si l'attention est à fenêtre glissante.
    const uint8_t * sliding;
};

namespace {

thread_local std::string last_error;

struct model : alfred_network {
    laya_config          config{};
    std::vector<uint8_t> sliding;
};

// Attention à plusieurs têtes ; `qkv` : (3 × largeur, longueur).
ggml_tensor * attention(ggml_context * ctx, const model & m, ggml_tensor * qkv, ggml_tensor * positions, float theta, ggml_tensor * mask) {
    const int64_t width = m.config.width, length = qkv->ne[1];
    auto          part  = [&](int index) {
        return ggml_cont(ctx, ggml_view_2d(ctx, qkv, width, length, qkv->nb[1], index * width * ggml_element_size(qkv)));
    };
    return alfred_attention(ctx, part(0), part(1), part(2), m.config.heads, positions, theta, mask);
}

void declare_weights(model & m) {
    const laya_config & c = m.config;
    auto vec = [&](const std::string & name, int64_t n) { m.add(name, GGML_TYPE_F32, n); };
    // Les poids publiés sont en f16 : rien ne se perd.
    auto mat = [&](const std::string & name, int64_t in, int64_t out) { m.add(name, GGML_TYPE_F16, in, out); };
    const int64_t w = c.width;
    vec("encoder.embeddings.norm.weight", w);
    for (int i = 0; i < c.layers; i++) {
        const std::string p = "encoder.layers." + std::to_string(i);
        if (i > 0) {
            vec(p + ".attn_norm.weight", w);
        }
        mat(p + ".attn.Wqkv.weight", w, 3 * w);
        mat(p + ".attn.Wo.weight", w, w);
        vec(p + ".mlp_norm.weight", w);
        mat(p + ".mlp.Wi.weight", w, 2 * c.mlp);
        mat(p + ".mlp.Wo.weight", c.mlp, w);
    }
    vec("encoder.final_norm.weight", w);
    m.add("type_emb.weight", GGML_TYPE_F32, w, 3);
    for (int i = 0; i < c.head_layers; i++) {
        const std::string p = "head.layers." + std::to_string(i);
        vec(p + ".norm1.weight", w);
        vec(p + ".norm1.bias", w);
        mat(p + ".self_attn.in_proj_weight", w, 3 * w);
        vec(p + ".self_attn.in_proj_bias", 3 * w);
        mat(p + ".self_attn.out_proj.weight", w, w);
        vec(p + ".self_attn.out_proj.bias", w);
        vec(p + ".norm2.weight", w);
        vec(p + ".norm2.bias", w);
        mat(p + ".linear1.weight", w, c.head_mlp);
        vec(p + ".linear1.bias", c.head_mlp);
        mat(p + ".linear2.weight", c.head_mlp, w);
        vec(p + ".linear2.bias", w);
    }
    vec("scorer.0.weight", w);
    vec("scorer.0.bias", w);
    mat("scorer.1.weight", w, w);
    vec("scorer.1.bias", w);
    mat("scorer.3.weight", w, 1);
    vec("scorer.3.bias", 1);
}

}  // namespace

ALFRED_API const char * laya_last_error() { return last_error.c_str(); }

ALFRED_API void laya_free(void * handle) { delete static_cast<model *>(handle); }

// Le moteur qui calcule : « Vulkan0 », « MTL0 », « CPU »…
ALFRED_API const char * laya_device(const void * handle) {
    return static_cast<const model *>(handle)->device();
}

ALFRED_API void * laya_init(const laya_config * config, bool cpu_only, int threads, alfred_weight_cb weight, void * data) {
    model * m = nullptr;
    try {
        m          = new model();
        m->config  = *config;
        m->sliding.assign(config->sliding, config->sliding + config->layers);
        m->open(cpu_only, threads, (size_t) (config->layers * 6 + config->head_layers * 12 + 16));
        declare_weights(*m);
        m->fill(weight, data);
        return m;
    } catch (const std::exception & error) {
        last_error = error.what();
        delete m;
        return nullptr;
    }
}

// Logits des options : `embeddings` (longueur × largeur), `type` de question, `markers` (positions des options).
ALFRED_API bool laya_run(void * handle, const float * embeddings, int length, int type, const int32_t * markers, int count, float * out) {
    try {
        model &             m   = *static_cast<model *>(handle);
        const laya_config & c   = m.config;
        ggml_context_ptr    own = m.graph_context();
        ggml_context *      ctx = own.get();
        auto input = [&](ggml_tensor * t) { ggml_set_input(t); return t; };
        ggml_tensor * embedded  = input(ggml_new_tensor_2d(ctx, GGML_TYPE_F32, c.width, length));
        ggml_tensor * positions = input(ggml_new_tensor_1d(ctx, GGML_TYPE_I32, length));
        ggml_tensor * chosen    = input(ggml_new_tensor_1d(ctx, GGML_TYPE_I32, count));
        ggml_tensor * kind      = input(ggml_new_tensor_1d(ctx, GGML_TYPE_I32, 1));
        // Fenêtre glissante : un jeton ne voit que ceux à `window` positions au plus.
        ggml_tensor * local = length > c.window + 1 ? input(ggml_new_tensor_2d(ctx, GGML_TYPE_F32, length, length)) : nullptr;

        ggml_tensor * h = m.norm(ctx, embedded, "encoder.embeddings.norm", c.eps, false);
        for (int i = 0; i < c.layers; i++) {
            const std::string p      = "encoder.layers." + std::to_string(i);
            ggml_tensor *     normed = i == 0 ? h : m.norm(ctx, h, p + ".attn_norm", c.eps, false);
            ggml_tensor *     qkv    = m.linear(ctx, normed, p + ".attn.Wqkv.weight");
            const bool        slides = m.sliding[(size_t) i] != 0;
            ggml_tensor *     a = attention(ctx, m, qkv, positions, slides ? c.theta_sliding : c.theta_full, slides ? local : nullptr);
            h                   = ggml_add(ctx, h, m.linear(ctx, a, p + ".attn.Wo.weight"));
            ggml_tensor * gated = m.linear(ctx, m.norm(ctx, h, p + ".mlp_norm", c.eps, false), p + ".mlp.Wi.weight");
            ggml_tensor * left  = ggml_cont(ctx, ggml_view_2d(ctx, gated, c.mlp, length, gated->nb[1], 0));
            ggml_tensor * right = ggml_cont(ctx, ggml_view_2d(ctx, gated, c.mlp, length, gated->nb[1], c.mlp * ggml_element_size(gated)));
            h = ggml_add(ctx, h, m.linear(ctx, ggml_mul(ctx, ggml_gelu_erf(ctx, left), right), p + ".mlp.Wo.weight"));
        }
        h = m.norm(ctx, h, "encoder.final_norm", c.eps, false);
        h = ggml_add(ctx, h, ggml_get_rows(ctx, m.get("type_emb.weight"), kind));
        for (int i = 0; i < c.head_layers; i++) {
            const std::string p   = "head.layers." + std::to_string(i);
            ggml_tensor *     qkv = m.linear(ctx, m.norm(ctx, h, p + ".norm1", 1e-5f, true), p + ".self_attn.in_proj_weight", p + ".self_attn.in_proj_bias");
            ggml_tensor *     a   = attention(ctx, m, qkv, nullptr, 0, nullptr);
            h                     = ggml_add(ctx, h, m.linear(ctx, a, p + ".self_attn.out_proj.weight", p + ".self_attn.out_proj.bias"));
            ggml_tensor * hidden  = ggml_relu(ctx, m.linear(ctx, m.norm(ctx, h, p + ".norm2", 1e-5f, true), p + ".linear1.weight", p + ".linear1.bias"));
            h                     = ggml_add(ctx, h, m.linear(ctx, hidden, p + ".linear2.weight", p + ".linear2.bias"));
        }
        ggml_tensor * options = m.norm(ctx, ggml_get_rows(ctx, h, chosen), "scorer.0", 1e-5f, true);
        options               = ggml_gelu_erf(ctx, m.linear(ctx, options, "scorer.1.weight", "scorer.1.bias"));
        options               = m.linear(ctx, options, "scorer.3.weight", "scorer.3.bias");
        ggml_cgraph * graph = m.allocate(ctx, options);
        std::vector<int32_t> order((size_t) length);
        for (int i = 0; i < length; i++) {
            order[(size_t) i] = i;
        }
        const int32_t row = type;
        ggml_backend_tensor_set(embedded, embeddings, 0, ggml_nbytes(embedded));
        ggml_backend_tensor_set(positions, order.data(), 0, ggml_nbytes(positions));
        ggml_backend_tensor_set(chosen, markers, 0, ggml_nbytes(chosen));
        ggml_backend_tensor_set(kind, &row, 0, sizeof(row));
        if (local) {
            std::vector<float> mask((size_t) length * length, 0.0f);
            for (int i = 0; i < length; i++) {
                for (int j = 0; j < length; j++) {
                    if (std::abs(i - j) > c.window) {
                        mask[(size_t) i * length + j] = -INFINITY;
                    }
                }
            }
            ggml_backend_tensor_set(local, mask.data(), 0, ggml_nbytes(local));
        }
        m.compute(graph);
        ggml_backend_tensor_get(options, out, 0, (size_t) count * sizeof(float));
        for (int i = 0; i < count; i++) {
            if (!std::isfinite(out[i])) {
                throw std::runtime_error("résultat invalide");
            }
        }
        return true;
    } catch (const std::exception & error) {
        last_error = error.what();
        return false;
    }
}
