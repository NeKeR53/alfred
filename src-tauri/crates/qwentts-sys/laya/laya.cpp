// Laya (mmBERT-base, une variante de ModernBERT, et sa tête de décision), calculé avec ggml : Vulkan, Metal ou
// processeur. Mêmes opérations que `decisions.rs` (candle). Les jetons et les plongements restent en Rust.

#include "ggml-alloc.h"
#include "ggml-backend.h"
#include "ggml-cpp.h"
#include "ggml-cpu.h"
#include "ggml.h"

#include <cmath>
#include <cstdint>
#include <cstring>
#include <map>
#include <stdexcept>
#include <string>
#include <vector>

#if defined(_WIN32)
#    if defined(QWEN_BUILD)
#        define LAYA_API extern "C" __declspec(dllexport)
#    else
#        define LAYA_API extern "C"
#    endif
#else
#    define LAYA_API extern "C" __attribute__((visibility("default")))
#endif

struct laya_config {
    int32_t width, heads, mlp, layers, head_layers, head_mlp, window;
    float   eps, theta_full, theta_sliding;
    // Un octet par couche : 1 si l'attention est à fenêtre glissante.
    const uint8_t * sliding;
};

// Écrit `count` flottants du poids `name` dans `out` ; rend faux s'il manque ou n'a pas cette taille.
typedef bool (*laya_weight_cb)(const char * name, float * out, int64_t count, void * data);

namespace {

thread_local std::string last_error;

struct model {
    laya_config                          config{};
    std::vector<uint8_t>                 sliding;
    ggml_backend_ptr                     gpu, cpu;
    ggml_backend_sched_ptr               sched;
    ggml_context_ptr                     weights;
    ggml_backend_buffer_ptr              buffer;
    std::map<std::string, ggml_tensor *> tensors;
    std::vector<uint8_t>                 graph_memory;

    ggml_tensor * get(const std::string & name) const { return tensors.at(name); }
};

constexpr size_t MAX_NODES = 4096;

ggml_tensor * norm(ggml_context * ctx, const model & m, ggml_tensor * x, const std::string & name, float eps, bool bias) {
    x = ggml_mul(ctx, ggml_norm(ctx, x, eps), m.get(name + ".weight"));
    return bias ? ggml_add(ctx, x, m.get(name + ".bias")) : x;
}

ggml_tensor * linear(ggml_context * ctx, const model & m, ggml_tensor * x, const std::string & weight, const std::string & bias = "") {
    x = ggml_mul_mat(ctx, m.get(weight), x);
    return bias.empty() ? x : ggml_add(ctx, x, m.get(bias));
}

// Attention à plusieurs têtes ; `qkv` : (3 × largeur, longueur).
ggml_tensor * attention(ggml_context * ctx, const model & m, ggml_tensor * qkv, ggml_tensor * positions, float theta, ggml_tensor * mask) {
    const int64_t width = m.config.width, heads = m.config.heads, head = width / heads, length = qkv->ne[1];
    auto split = [&](int part) {
        ggml_tensor * view = ggml_view_2d(ctx, qkv, width, length, qkv->nb[1], part * width * ggml_element_size(qkv));
        return ggml_reshape_3d(ctx, ggml_cont(ctx, view), head, heads, length);
    };
    ggml_tensor * q = split(0);
    ggml_tensor * k = split(1);
    ggml_tensor * v = split(2);
    if (positions) {
        q = ggml_rope_ext(ctx, q, positions, nullptr, (int) head, GGML_ROPE_TYPE_NEOX, 0, theta, 1, 0, 1, 0, 0);
        k = ggml_rope_ext(ctx, k, positions, nullptr, (int) head, GGML_ROPE_TYPE_NEOX, 0, theta, 1, 0, 1, 0, 0);
    }
    q = ggml_cont(ctx, ggml_permute(ctx, q, 0, 2, 1, 3));
    k = ggml_cont(ctx, ggml_permute(ctx, k, 0, 2, 1, 3));
    v = ggml_cont(ctx, ggml_permute(ctx, v, 1, 2, 0, 3));
    ggml_tensor * scores = ggml_mul_mat(ctx, k, q);
    scores = ggml_soft_max_ext(ctx, scores, mask, 1.0f / std::sqrt((float) head), 0.0f);
    ggml_tensor * out = ggml_mul_mat(ctx, v, scores);
    return ggml_cont_2d(ctx, ggml_permute(ctx, out, 0, 2, 1, 3), width, length);
}

void build_weights(model & m, laya_weight_cb weight, void * data) {
    const laya_config & c = m.config;
    const size_t        count = (size_t) (c.layers * 6 + c.head_layers * 12 + 16);
    m.weights.reset(ggml_init({ count * ggml_tensor_overhead(), nullptr, true }));
    auto add = [&](const std::string & name, ggml_type type, int64_t a, int64_t b = 1) {
        ggml_tensor * t = b == 1 ? ggml_new_tensor_1d(m.weights.get(), type, a) : ggml_new_tensor_2d(m.weights.get(), type, a, b);
        ggml_set_name(t, name.c_str());
        m.tensors[name] = t;
    };
    auto vec = [&](const std::string & name, int64_t n) { add(name, GGML_TYPE_F32, n); };
    // Les poids publiés sont en f16 : rien ne se perd.
    auto mat = [&](const std::string & name, int64_t in, int64_t out) { add(name, GGML_TYPE_F16, in, out); };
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
    add("type_emb.weight", GGML_TYPE_F32, w, 3);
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
    m.buffer.reset(ggml_backend_alloc_ctx_tensors(m.weights.get(), m.gpu ? m.gpu.get() : m.cpu.get()));
    if (!m.buffer) {
        throw std::runtime_error("mémoire insuffisante");
    }
    ggml_backend_buffer_set_usage(m.buffer.get(), GGML_BACKEND_BUFFER_USAGE_WEIGHTS);
    std::vector<float>       values;
    std::vector<ggml_fp16_t> half;
    for (auto & [name, t] : m.tensors) {
        const int64_t n = ggml_nelements(t);
        values.resize((size_t) n);
        if (!weight(name.c_str(), values.data(), n, data)) {
            throw std::runtime_error("poids " + name + " absent ou de taille inattendue");
        }
        if (t->type == GGML_TYPE_F16) {
            half.resize((size_t) n);
            ggml_fp32_to_fp16_row(values.data(), half.data(), n);
            ggml_backend_tensor_set(t, half.data(), 0, (size_t) n * sizeof(ggml_fp16_t));
        } else {
            ggml_backend_tensor_set(t, values.data(), 0, (size_t) n * sizeof(float));
        }
    }
}

}  // namespace

LAYA_API const char * laya_last_error() { return last_error.c_str(); }

LAYA_API void laya_free(void * handle) { delete static_cast<model *>(handle); }

// Le moteur qui calcule : « Vulkan0 », « MTL0 », « CPU »…
LAYA_API const char * laya_device(const void * handle) {
    const model * m = static_cast<const model *>(handle);
    return ggml_backend_name(m->gpu ? m->gpu.get() : m->cpu.get());
}

LAYA_API void * laya_init(const laya_config * config, bool cpu_only, int threads, laya_weight_cb weight, void * data) {
    model * m = nullptr;
    try {
        m          = new model();
        m->config  = *config;
        m->sliding.assign(config->sliding, config->sliding + config->layers);
        if (!cpu_only) {
            ggml_backend_dev_t device = ggml_backend_dev_by_type(GGML_BACKEND_DEVICE_TYPE_GPU);
            if (!device) {
                device = ggml_backend_dev_by_type(GGML_BACKEND_DEVICE_TYPE_IGPU);
            }
            if (device) {
                m->gpu.reset(ggml_backend_dev_init(device, nullptr));
            }
        }
        m->cpu.reset(ggml_backend_cpu_init());
        ggml_backend_cpu_set_n_threads(m->cpu.get(), threads);
        build_weights(*m, weight, data);
        std::vector<ggml_backend_t> backends;
        if (m->gpu) {
            backends.push_back(m->gpu.get());
        }
        backends.push_back(m->cpu.get());
        // Une opération que la carte graphique ne sait pas faire passe au processeur.
        m->sched.reset(ggml_backend_sched_new(backends.data(), nullptr, (int) backends.size(), MAX_NODES, false, true));
        m->graph_memory.resize(MAX_NODES * ggml_tensor_overhead() + ggml_graph_overhead_custom(MAX_NODES, false));
        return m;
    } catch (const std::exception & error) {
        last_error = error.what();
        delete m;
        return nullptr;
    }
}

// Logits des options : `embeddings` (longueur × largeur), `type` de question, `markers` (positions des options).
LAYA_API bool laya_run(void * handle, const float * embeddings, int length, int type, const int32_t * markers, int count, float * out) {
    try {
        model &             m   = *static_cast<model *>(handle);
        const laya_config & c   = m.config;
        ggml_context_ptr    own(ggml_init({ m.graph_memory.size(), m.graph_memory.data(), true }));
        ggml_context *      ctx = own.get();
        auto input = [&](ggml_tensor * t) { ggml_set_input(t); return t; };
        ggml_tensor * embedded  = input(ggml_new_tensor_2d(ctx, GGML_TYPE_F32, c.width, length));
        ggml_tensor * positions = input(ggml_new_tensor_1d(ctx, GGML_TYPE_I32, length));
        ggml_tensor * chosen    = input(ggml_new_tensor_1d(ctx, GGML_TYPE_I32, count));
        ggml_tensor * kind      = input(ggml_new_tensor_1d(ctx, GGML_TYPE_I32, 1));
        // Fenêtre glissante : un jeton ne voit que ceux à `window` positions au plus.
        ggml_tensor * local = length > c.window + 1 ? input(ggml_new_tensor_2d(ctx, GGML_TYPE_F32, length, length)) : nullptr;

        ggml_tensor * h = norm(ctx, m, embedded, "encoder.embeddings.norm", c.eps, false);
        for (int i = 0; i < c.layers; i++) {
            const std::string p      = "encoder.layers." + std::to_string(i);
            ggml_tensor *     normed = i == 0 ? h : norm(ctx, m, h, p + ".attn_norm", c.eps, false);
            ggml_tensor *     qkv    = linear(ctx, m, normed, p + ".attn.Wqkv.weight");
            const bool        slides = m.sliding[(size_t) i] != 0;
            ggml_tensor *     a = attention(ctx, m, qkv, positions, slides ? c.theta_sliding : c.theta_full, slides ? local : nullptr);
            h                   = ggml_add(ctx, h, linear(ctx, m, a, p + ".attn.Wo.weight"));
            ggml_tensor * gated = linear(ctx, m, norm(ctx, m, h, p + ".mlp_norm", c.eps, false), p + ".mlp.Wi.weight");
            ggml_tensor * left  = ggml_cont(ctx, ggml_view_2d(ctx, gated, c.mlp, length, gated->nb[1], 0));
            ggml_tensor * right = ggml_cont(ctx, ggml_view_2d(ctx, gated, c.mlp, length, gated->nb[1], c.mlp * ggml_element_size(gated)));
            h = ggml_add(ctx, h, linear(ctx, m, ggml_mul(ctx, ggml_gelu_erf(ctx, left), right), p + ".mlp.Wo.weight"));
        }
        h = norm(ctx, m, h, "encoder.final_norm", c.eps, false);
        h = ggml_add(ctx, h, ggml_get_rows(ctx, m.get("type_emb.weight"), kind));
        for (int i = 0; i < c.head_layers; i++) {
            const std::string p   = "head.layers." + std::to_string(i);
            ggml_tensor *     qkv = linear(ctx, m, norm(ctx, m, h, p + ".norm1", 1e-5f, true), p + ".self_attn.in_proj_weight", p + ".self_attn.in_proj_bias");
            ggml_tensor *     a   = attention(ctx, m, qkv, nullptr, 0, nullptr);
            h                     = ggml_add(ctx, h, linear(ctx, m, a, p + ".self_attn.out_proj.weight", p + ".self_attn.out_proj.bias"));
            ggml_tensor * hidden  = ggml_relu(ctx, linear(ctx, m, norm(ctx, m, h, p + ".norm2", 1e-5f, true), p + ".linear1.weight", p + ".linear1.bias"));
            h                     = ggml_add(ctx, h, linear(ctx, m, hidden, p + ".linear2.weight", p + ".linear2.bias"));
        }
        ggml_tensor * options = norm(ctx, m, ggml_get_rows(ctx, h, chosen), "scorer.0", 1e-5f, true);
        options               = ggml_gelu_erf(ctx, linear(ctx, m, options, "scorer.1.weight", "scorer.1.bias"));
        options               = linear(ctx, m, options, "scorer.3.weight", "scorer.3.bias");
        ggml_set_output(options);
        ggml_cgraph * graph = ggml_new_graph_custom(ctx, MAX_NODES, false);
        ggml_build_forward_expand(graph, options);

        ggml_backend_sched_reset(m.sched.get());
        if (!ggml_backend_sched_alloc_graph(m.sched.get(), graph)) {
            throw std::runtime_error("mémoire insuffisante");
        }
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
        if (ggml_backend_sched_graph_compute(m.sched.get(), graph) != GGML_STATUS_SUCCESS) {
            throw std::runtime_error("calcul interrompu");
        }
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
