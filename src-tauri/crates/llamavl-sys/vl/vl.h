// API d'Alfred autour de llama.cpp et libmtmd : comprendre une image (Qwen2.5-VL). Seuls ces symboles sortent de la
// bibliothèque (Mac : `ld -r`, Windows : DLL).
#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef _WIN32
#  ifdef VL_BUILD
#    define VL_API __declspec(dllexport)
#  else
#    define VL_API __declspec(dllimport)
#  endif
#else
#  define VL_API __attribute__((visibility("default")))
#endif

#ifdef __cplusplus
extern "C" {
#endif

// Version de cette API : la liaison Rust la vérifie.
#define VL_ABI_VERSION 1

VL_API int vl_abi_version(void);

// Charge le modèle de langue (GGUF) et son projecteur d'images (mmproj). `cpu_only` : sans carte graphique.
// `image_max_tokens` : plafond de jetons d'une image (0 : celui du modèle). Rend NULL en cas d'échec (vl_last_error).
VL_API void * vl_init(const char * model_path, const char * mmproj_path, bool cpu_only, int n_threads, int n_ctx,
                      int image_max_tokens);

// Où se fait le calcul : nom du périphérique (« Metal », « Vulkan0 », « CPU »).
VL_API const char * vl_device(const void * vl);

// Répond à `question` sur une image donnée en pixels RVB (3 octets par pixel, ligne après ligne). `system` peut être
// NULL. Rend une chaîne à libérer par vl_string_free, ou NULL en cas d'échec (vl_last_error). Les jetons de l'image
// et de la réponse sont comptés dans `n_image_tokens` et `n_answer_tokens` s'ils ne sont pas NULL.
VL_API char * vl_ask(void * vl, const uint8_t * rgb, uint32_t width, uint32_t height, const char * system,
                     const char * question, int max_tokens, int * n_image_tokens, int * n_answer_tokens);

VL_API void vl_string_free(char * text);
VL_API void vl_free(void * vl);

// Dernière erreur du fil appelant.
VL_API const char * vl_last_error(void);

#ifdef __cplusplus
}
#endif
