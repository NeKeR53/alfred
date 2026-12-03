// Ce que les réseaux d'Alfred (Laya, e5) partagent : moteur de calcul, poids, erreurs.
#pragma once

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
#        define ALFRED_API extern "C" __declspec(dllexport)
#    else
#        define ALFRED_API extern "C"
#    endif
#else
#    define ALFRED_API extern "C" __attribute__((visibility("default")))
#endif

// Écrit `count` flottants du poids `name` dans `out` ; rend faux s'il manque ou n'a pas cette taille.
typedef bool (*alfred_weight_cb)(const char * name, float * out, int64_t count, void * data);

struct alfred_network {
    static constexpr size_t MAX_NODES = 4096;

    ggml_backend_ptr                     gpu, cpu;
    ggml_backend_sched_ptr               sched;
    ggml_context_ptr                     weights;
    ggml_backend_buffer_ptr              buffer;
    std::map<std::string, ggml_tensor *> tensors;
    std::vector<uint8_t>                 graph_memory;

    ggml_backend_t main() const { return gpu ? gpu.get() : cpu.get(); }
    const char *   device() const { return ggml_backend_name(main()); }
    ggml_tensor *  get(const std::string & name) const { return tensors.at(name); }

    void open(bool cpu_only, int threads, size_t weight_count) {
        if (!cpu_only) {
            ggml_backend_dev_t device = ggml_backend_dev_by_type(GGML_BACKEND_DEVICE_TYPE_GPU);
            if (!device) {
                device = ggml_backend_dev_by_type(GGML_BACKEND_DEVICE_TYPE_IGPU);
            }
            if (device) {
                gpu.reset(ggml_backend_dev_init(device, nullptr));
            }
        }
        cpu.reset(ggml_backend_cpu_init());
        ggml_backend_cpu_set_n_threads(cpu.get(), threads);
        weights.reset(ggml_init({ weight_count * ggml_tensor_overhead(), nullptr, true }));
    }

    void add(const std::string & name, ggml_type type, int64_t a, int64_t b = 1) {
        ggml_tensor * t = b == 1 ? ggml_new_tensor_1d(weights.get(), type, a) : ggml_new_tensor_2d(weights.get(), type, a, b);
        ggml_set_name(t, name.c_str());
        tensors[name] = t;
    }

    // Lit les poids déclarés et prépare le calcul.
    void fill(alfred_weight_cb weight, void * data) {
        buffer.reset(ggml_backend_alloc_ctx_tensors(weights.get(), main()));
        if (!buffer) {
            throw std::runtime_error("mémoire insuffisante");
        }
        ggml_backend_buffer_set_usage(buffer.get(), GGML_BACKEND_BUFFER_USAGE_WEIGHTS);
        std::vector<float>       values;
        std::vector<ggml_fp16_t> half;
        for (auto & [name, t] : tensors) {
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
        std::vector<ggml_backend_t> backends;
        if (gpu) {
            backends.push_back(gpu.get());
        }
        backends.push_back(cpu.get());
        // Une opération que la carte graphique ne sait pas faire passe au processeur.
        sched.reset(ggml_backend_sched_new(backends.data(), nullptr, (int) backends.size(), MAX_NODES, false, true));
        graph_memory.resize(MAX_NODES * ggml_tensor_overhead() + ggml_graph_overhead_custom(MAX_NODES, false));
    }

    ggml_context_ptr graph_context() { return ggml_context_ptr(ggml_init({ graph_memory.size(), graph_memory.data(), true })); }

    ggml_cgraph * allocate(ggml_context * ctx, ggml_tensor * output) {
        ggml_set_output(output);
        ggml_cgraph * graph = ggml_new_graph_custom(ctx, MAX_NODES, false);
        ggml_build_forward_expand(graph, output);
        ggml_backend_sched_reset(sched.get());
        if (!ggml_backend_sched_alloc_graph(sched.get(), graph)) {
            throw std::runtime_error("mémoire insuffisante");
        }
        return graph;
    }

    void compute(ggml_cgraph * graph) {
        if (ggml_backend_sched_graph_compute(sched.get(), graph) != GGML_STATUS_SUCCESS) {
            throw std::runtime_error("calcul interrompu");
        }
    }

    ggml_tensor * norm(ggml_context * ctx, ggml_tensor * x, const std::string & name, float eps, bool bias) const {
        x = ggml_mul(ctx, ggml_norm(ctx, x, eps), get(name + ".weight"));
        return bias ? ggml_add(ctx, x, get(name + ".bias")) : x;
    }

    ggml_tensor * linear(ggml_context * ctx, ggml_tensor * x, const std::string & weight, const std::string & bias = "") const {
        x = ggml_mul_mat(ctx, get(weight), x);
        return bias.empty() ? x : ggml_add(ctx, x, get(bias));
    }
};

// Attention à plusieurs têtes sur q, k, v de forme (largeur, longueur) ; `rope` nul : sans rotation.
inline ggml_tensor * alfred_attention(ggml_context * ctx, ggml_tensor * q, ggml_tensor * k, ggml_tensor * v, int64_t heads,
                                      ggml_tensor * positions, float theta, ggml_tensor * mask) {
    const int64_t width = q->ne[0], length = q->ne[1], head = width / heads;
    q = ggml_reshape_3d(ctx, q, head, heads, length);
    k = ggml_reshape_3d(ctx, k, head, heads, length);
    v = ggml_reshape_3d(ctx, v, head, heads, length);
    if (positions) {
        q = ggml_rope_ext(ctx, q, positions, nullptr, (int) head, GGML_ROPE_TYPE_NEOX, 0, theta, 1, 0, 1, 0, 0);
        k = ggml_rope_ext(ctx, k, positions, nullptr, (int) head, GGML_ROPE_TYPE_NEOX, 0, theta, 1, 0, 1, 0, 0);
    }
    q = ggml_cont(ctx, ggml_permute(ctx, q, 0, 2, 1, 3));
    k = ggml_cont(ctx, ggml_permute(ctx, k, 0, 2, 1, 3));
    v = ggml_cont(ctx, ggml_permute(ctx, v, 1, 2, 0, 3));
    ggml_tensor * scores = ggml_soft_max_ext(ctx, ggml_mul_mat(ctx, k, q), mask, 1.0f / std::sqrt((float) head), 0.0f);
    ggml_tensor * out    = ggml_mul_mat(ctx, v, scores);
    return ggml_cont_2d(ctx, ggml_permute(ctx, out, 0, 2, 1, 3), width, length);
}
