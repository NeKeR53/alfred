# llamavl-sys

Compréhension des images (Qwen2.5-VL) pour Alfred : sources de [llama.cpp](https://github.com/ggml-org/llama.cpp)
(MIT) à la version **v1.1.1** (commit `1579b02545274244eb159d204218d8dfab37baf0`, 2026-12-04), réduites à la
bibliothèque `llama`, à `libmtmd` (`tools/mtmd`) et aux moteurs ggml processeur, Metal et Vulkan. Rien n'y est modifié.

`vl/` est à Alfred : une petite API C (`vl_init`, `vl_ask`, `vl_free`…) qui charge le modèle et son projecteur
d'images (mmproj), puis répond à une question sur une image (gabarit ChatML de Qwen2.5-VL, réponse sans hasard).

`vl/` porte aussi les empreintes de texte (`vr_init_embed`, `vr_embed`, `Encoder` en Rust) : EmbeddingGemma, pour la
recherche par le sens.

La voix (`qwentts-sys`) et la dictée (`transcribe-cpp`) embarquent chacune leur ggml, dans une autre version. Les
symboles de celui-ci sont donc cachés : sur Mac, les bibliothèques sont fondues en un objet qui n'exporte que `vl_*`
(`ld -r`), et la classe Objective-C de Metal est renommée (`AlfredVlMetalClass`) ; sous Windows, ce sont des DLL
chargées à l'exécution (`vl-vulkan.dll`, sinon `vl-cpu.dll`).

Mettre à jour : recopier depuis le dépôt de llama.cpp, au nouveau tag, `CMakeLists.txt`, `LICENSE`, `licenses/`,
`cmake/`, `include/`, `src/`, `ggml/` (sans les moteurs autres que `ggml-cpu`, `ggml-metal`, `ggml-vulkan`),
`tools/mtmd/` (sans les tests ni les médias d'essai) et `vendor/` (`hash`, `miniaudio`, `nlohmann`, `sheredom`,
`stb`), puis revoir `vl/vl.cpp` (API de llama.cpp) et `VL_ABI_VERSION`.
