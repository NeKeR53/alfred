# qwentts-sys

Sources de [qwentts.cpp](https://github.com/ServeurpersoCom/qwentts.cpp) (MIT) au commit
`2edb35f87b709a070b2d5379f77e5c52a1daa585` et de son ggml (MIT) au commit
`ef4555b7aede4467a5de803b103615e0a5f30dd8`, réduites à la bibliothèque et aux moteurs processeur, Metal et Vulkan. Rien
n'y est modifié : pour mettre à jour, recopier `src/` dans `vendor/qwen` et les mêmes dossiers de ggml, puis revoir
`CMakeLists.txt` et les structures de `src/lib.rs` (`QT_ABI_VERSION`).

`laya/` est à Alfred : le modèle de décision Laya et celui de la recherche par le sens (e5), calculés avec le même ggml
(`decisions.rs` et `module_semantic.rs` en gardent la version candle).

Le moteur de dictée embarque lui aussi ggml, dans une autre version. Les symboles de celui-ci sont donc cachés :
sur Mac, les bibliothèques sont fondues en un objet qui n'exporte que `qt_*`, `laya_*` et `e5_*` (`ld -r`) ; sous Windows, ce sont des DLL
chargées à l'exécution (`qwen-vulkan.dll`, sinon `qwen-cpu.dll`).
