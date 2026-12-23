// API d'Alfred autour de llama.cpp et libmtmd : comprendre une image (Qwen-VL, `vl_*`) et lire un texte pour en
// tirer les états cachés de quelques couches ou son empreinte
// (`vr_*` : le lecteur des décisions apprises, la recherche par le sens). Seuls ces symboles sortent
// de la bibliothèque (Mac : `ld -r`, Windows : DLL).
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
#define VL_ABI_VERSION 3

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

// Dernière erreur du fil appelant (vl_* et vr_*).
VL_API const char * vl_last_error(void);

// --- Lecteur : un modèle de langue (GGUF) lu sans génération, pour les états cachés de quelques couches.

// Charge le modèle. `n_ctx` : jetons au plus par lecture. Rend NULL en cas d'échec (vl_last_error).
VL_API void * vr_init(const char * model_path, bool cpu_only, int n_threads, int n_ctx);

// Où se fait le calcul : « Metal », « Vulkan0 », « CPU ».
VL_API const char * vr_device(const void * vr);

// Largeur des états cachés, nombre de couches, jetons au plus par lecture.
VL_API int vr_n_embd(const void * vr);
VL_API int vr_n_layer(const void * vr);
VL_API int vr_n_ctx(const void * vr);

// Découpe `text` en jetons ; aucun jeton spécial n'est interprété. `add_special` : ajoute les marques de début et de
// fin que le modèle attend. Rend le nombre de jetons ; s'il dépasse
// `max_tokens`, son opposé (rien n'est écrit au-delà).
VL_API int vr_tokenize(const void * vr, const char * text, int text_len, bool add_special, int32_t * tokens, int max_tokens);

// Lit `tokens` d'une traite (mémoire vidée avant) et copie, pour chaque couche de `layers` (indices à partir de 0),
// la sortie de la couche (flux résiduel, avant la normalisation finale) de chaque jeton : `out` reçoit
// n_layers × n_tokens × n_embd flottants, couche après couche. Rend 0, ou -1 en cas d'échec (vl_last_error).
VL_API int vr_read(void * vr, const int32_t * tokens, int n_tokens, const int32_t * layers, int n_layers, float * out);

// Charge un modèle d'empreintes de texte (EmbeddingGemma…), à libérer par vr_free. `n_batch` : jetons au plus par
// calcul, tous textes compris.
VL_API void * vr_init_embed(const char * model_path, bool cpu_only, int n_threads, int n_batch);

// Une empreinte par texte (réduction prévue par le modèle, non normée) : `tokens` porte les textes bout à bout,
// `lengths` leur nombre de jetons. `out` reçoit n_texts × n_embd flottants. Rend 0, ou -1 en cas d'échec.
#define VR_MAX_TEXTS 16
VL_API int vr_embed(void * vr, const int32_t * tokens, const int32_t * lengths, int n_texts, float * out);

VL_API void vr_free(void * vr);

#ifdef __cplusplus
}
#endif
