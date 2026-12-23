# Modèles locaux : source, cache et Artifactory

Plusieurs fonctions d’Alfred calculent sur l’ordinateur avec un modèle téléchargé une seule fois, à la demande :

| Rubrique | Modèle | Taille | Téléchargé par |
| --- | --- | --- | --- |
| Recherche par le sens (Réglages › Modèles › Voir, entendre, chercher) | `ggml-org/embeddinggemma-300M-GGUF` (Q8_0 ; EmbeddingGemma de Google, [conditions d’utilisation de Gemma](https://ai.google.dev/gemma/terms) : usage commercial permis, usages interdits listés par Google). Avant : `BAAI/bge-m3` (2,3 Go) puis `intfloat/multilingual-e5-small`, qui servent tant qu’il n’est pas là | 318 Mo | Alfred, et **tout seul** sur un poste qui a déjà un modèle d’avant (voir ci-dessous) |
| Décisions locales, `ai.decide` (Réglages › Modèles › Voir, entendre, chercher) | `convaiinnovations/laya-multilingual` | 647 Mo | Alfred |
| Dictée (Réglages › Modèles › Voir, entendre, chercher) | `handy-computer/*-gguf` et `ggerganov/whisper.cpp`, un fichier par modèle | 74 Mo à 2,9 Go | Alfred |
| Voix d’Alfred (Réglages › Voix › Alfred parle) | `Serveurperso/Qwen3-TTS-GGUF` (0.6B 8 bits et son codec) | 1,2 Go | Alfred |
| Lecture des images, OCR (Réglages › Modèles › Voir, entendre, chercher) | `PaddlePaddle/PP-OCRv6_small_det_onnx` et `PaddlePaddle/PP-OCRv6_small_rec_onnx` | 30 Mo | Alfred |
| Séparation des voix des réunions | `handy-computer/Nemotron-3-Diarization-gguf` (Q8_0 ; modèle de NVIDIA, licence OpenMDW 1.1) et `hbredin/wespeaker-voxceleb-resnet34-LM` (empreinte d’une voix). Avant : `onnx-community/pyannote-segmentation-3.0`, qui sert tant que Nemotron n’est pas là | 129 Mo | Alfred, et **tout seul** sur un poste qui a déjà le modèle d’avant (voir ci-dessous) |
| Aiguilleur de la pastille, décisions apprises (AP-91) | `ggml-org/Qwen3.5-0.8B-GGUF` (Q8_0) et `nandakishorm/vega-U` (Laya 0.5) | 858 Mo | Alfred, **tout seul** (voir ci-dessous) |
| Compréhension des images (Réglages › Modèles › Voir, entendre, chercher) | `Qwen/Qwen3-VL-4B-Instruct-GGUF` (conseillé), `ggml-org/Qwen2.5-VL-7B-Instruct-GGUF`, `ggml-org/Qwen2.5-VL-3B-Instruct-GGUF` : modèle Q4_K_M et projecteur d’images f16 | 3,1 à 5,6 Go | Alfred |

Tous passent par la même **source des modèles** (ci-dessous) : Hugging Face, ou le miroir de l’entreprise.

## Révision

Alfred prend la **dernière révision**, celle que la source annonce pour `main` : la dernière version publiée sur
huggingface.co, ou l’identifiant que renvoie un miroir (Artifactory ignore la révision demandée et annonce un
identifiant à lui, qui n’existe pas sur huggingface.co). Une fois tous les fichiers en place, la révision est notée
dans le cache (`refs/main`, comme Python) : c’est la révision installée, affichée discrètement dans Réglages › Modèles › Voir, entendre, chercher
(« Version 614241f »).

Une mise à jour ne se fait **jamais toute seule** : seulement quand l’utilisateur clique « Télécharger »,
« Télécharger à nouveau » ou « Réessayer ». Le modèle en mémoire est alors remplacé au prochain usage.

Si une révision plus récente change de format (configuration, noms de tenseurs) et qu’Alfred ne sait plus la
charger, la rubrique le dit : « la version … du modèle … n’est pas prise en charge par cette version d’Alfred (…).
Une mise à jour d’Alfred est nécessaire. » Il en va de même si la liste des fichiers n’a plus un fichier qu’Alfred lit.

## Intégrité

Alfred ne compare plus les fichiers à des empreintes inscrites dans son code. Chaque fichier est vérifié avec ce que
la source annonce elle-même :

1. l’empreinte SHA-256 des gros fichiers (LFS), dans la liste des fichiers (`lfs.sha256`, demandée par
   `?blobs=true`) ;
2. sinon l’en-tête `X-Linked-Etag` de la réponse du fichier ;
3. sans empreinte annoncée (petits fichiers, ou miroir qui n’en donne pas), sa taille (`size` de la liste,
   `X-Linked-Size` ou `Content-Length`).

Cela couvre un téléchargement abîmé ou tronqué : le fichier est écarté, avec une erreur qui le nomme. Un fichier ne
prend sa place dans le cache qu’une fois vérifié.

## Téléchargement

**Depuis huggingface.co**, Alfred emploie [`hf-hub`](https://crates.io/crates/hf-hub) 1.0.0, la bibliothèque Rust de
Hugging Face : `snapshot_download` des seuls fichiers du modèle, par Xet quand le dépôt l’annonce. Alfred vérifie
ensuite l’empreinte SHA-256 des fichiers LFS. Sous Windows, il efface la copie que la bibliothèque laisse dans `blobs/`.

**Depuis un miroir** (réglage ou `HF_ENDPOINT`), Alfred garde le GET simple : Xet irait chercher le contenu chez Hugging
Face sans passer par le miroir, et la bibliothèque exige des en-têtes (`X-Repo-Commit`) qu’un miroir ne renvoie pas
forcément. Alfred suit le déroulé de `snapshot_download`, que la documentation d’Artifactory demande pour résoudre un modèle :

1. la liste des fichiers : `GET <source>/api/models/<dépôt>/revision/main?blobs=true`, puis sans `?blobs=true` si
   le miroir le refuse. Elle doit porter chacun des fichiers qu’Alfred lit ;
2. chaque fichier : `GET <source>/<dépôt>/resolve/<révision annoncée>/<fichier>`, puis `…/resolve/main/…` si le
   miroir ne sert pas la première ; un simple GET, sans demande de plage. Les fichiers sont rangés sous
   `snapshots/<révision annoncée>/`.

Les redirections (le CDN de huggingface.co) sont suivies par Alfred lui-même : les en-têtes `X-Linked-*` sont lus
sur la première réponse, et le jeton n’est jamais envoyé à un autre hôte que celui de la source.

Pas de délai d’attente : la première fois, Artifactory peut mettre longtemps à répondre, le temps de récupérer le
fichier chez Hugging Face. C’est ce que sa documentation obtient en Python avec `etag_timeout=86400` ou
`HF_HUB_ETAG_TIMEOUT` ; Alfred attend sans limite.

TLS : le téléchargement emploie le client HTTP d’Alfred (reqwest, rustls) avec les **certificats racines du système** —
Trousseau d’accès sur Mac, magasin de certificats sur Windows. Un certificat d’entreprise installé sur le poste est
donc accepté. Le proxy du système est suivi, ainsi que `HTTPS_PROXY`.

## Source

Dans l’ordre :

1. **Réglages › Modèles › Voir, entendre, chercher → Les modèles d’ici viennent de**, « Miroir de l’entreprise » : l’adresse saisie ;
2. la variable **`HF_ENDPOINT`** ;
3. `https://huggingface.co`.

La rubrique indique la source utilisée et d’où elle vient.

## Jeton

Dans l’ordre :

1. le jeton saisi avec l’adresse du réglage, rangé dans le trousseau (il n’est envoyé qu’à cette adresse) ;
2. la variable **`HF_TOKEN`**, sinon `HUGGING_FACE_HUB_TOKEN` ;
3. le fichier de `huggingface-cli login` : `HF_TOKEN_PATH`, sinon `$HF_HOME/token`, sinon `~/.cache/huggingface/token`.
   Jamais lu si `HF_HUB_DISABLE_IMPLICIT_TOKEN` vaut vrai.

`HF_HUB_OFFLINE` vrai : aucun téléchargement.

Il part dans l’en-tête `Authorization: Bearer …`. Il n’apparaît dans aucun journal ni message d’erreur.

## Emplacement

Le cache Hugging Face standard, partagé avec Python : `HF_HUB_CACHE`, sinon `HUGGINGFACE_HUB_CACHE`, sinon `$HF_HOME/hub`, sinon
`$XDG_CACHE_HOME/huggingface/hub`, sinon `~/.cache/huggingface/hub` (sous
Windows, `%USERPROFILE%\.cache\huggingface\hub`). Comme en Python, le contenu est dans
`models--<org>--<nom>/blobs/<etag>` et `models--<org>--<nom>/snapshots/<révision>/<fichier>` le désigne par un lien
(sous Windows, sans droit de créer un lien, le fichier y est déplacé). Un fichier déjà dans le dossier de la révision
annoncée (téléchargé par Python, ou avant une coupure) n’est pas téléchargé à nouveau.

Alfred lit le modèle installé dans cet ordre : la révision notée dans `refs/main`, si elle est complète ; la copie du
cache à la révision que figeaient les versions précédentes d’Alfred ; puis l’ancien dossier
`<données d’Alfred>/models/<modèle>` (le Laya déjà téléchargé y reste lu tel quel, sans nouveau téléchargement).

## Pointer Alfred vers un Artifactory

Un dépôt distant Artifactory de type **Hugging Face** (`huggingfaceml`) se présente comme huggingface.co à cette
adresse :

```text
https://<serveur>/artifactory/api/huggingfaceml/<clé du dépôt>
```

où `<clé du dépôt>` est le nom affiché dans « Set Up A Hugging Face Client » (champ Repository), par exemple
`https://jfrog.exemple.fr/artifactory/api/huggingfaceml/huggingface`.

- **Avec le réglage** (conseillé sur Mac) : Réglages › Modèles › Voir, entendre, chercher, « Les modèles d’ici viennent de », « Miroir de
  l’entreprise », l’adresse ci-dessus, et le jeton d’identité Artifactory si le dépôt en demande un.
- **Avec les variables** : `HF_ENDPOINT` (et `HF_TOKEN`), comme pour Python. Sur Mac, une application ouverte depuis le
  Dock ou le Finder ne voit pas les variables du terminal (`~/.zshrc`) : elles ne s’appliquent que si Alfred est
  lancé depuis ce terminal, d’où le réglage. Sous Windows, une variable d’utilisateur (Paramètres → Variables
  d’environnement) s’applique à Alfred au prochain lancement.

## Voix

### Dictée

Réglages › Modèles › Voir, entendre, chercher propose des modèles de Hugging Face, chacun avec sa taille et ce qu’il apporte. Tous
comprennent le français. Alfred les lit avec **transcribe.cpp** (crate `transcribe-cpp`, le moteur de Handy, MIT).

| Modèle | Dépôt | Taille | Licence |
| --- | --- | --- | --- |
| Parakeet Ultra (conseillé) | `handy-computer/parakeet-ultra-gguf` | 706 Mo | CC BY 4.0 (moondream, d’après NVIDIA) |
| Parakeet V3 | `handy-computer/parakeet-tdt-0.6b-v3-gguf` | 705 Mo | CC BY 4.0 (NVIDIA) |
| Qwen3-ASR 0.6B | `handy-computer/Qwen3-ASR-0.6B-gguf` | 811 Mo | Apache 2.0 |
| Whisper tiny à large-v3 | `ggerganov/whisper.cpp` (`ggml-<niveau>.bin`) | 74 Mo à 2,9 Go | MIT |

Parakeet reçoit les noms connus du poste (voix enregistrées, agents, modules ; `voice/names.rs`) pour les écrire juste. Whisper
non : il mettrait presque deux fois plus de temps.

« Télécharger » passe par le même code que e5 et Laya (`model_files.rs`) : mêmes variables, empreinte, progression et
erreurs. Le niveau téléchargé sert aussitôt ; un niveau déjà là se choisit d’un clic
(« Utiliser »). Le dépôt de Whisper range tous ses niveaux : télécharger un niveau avance `refs/main`, et ceux déjà téléchargés
restent reconnus dans leur révision. Un contenu déjà présent dans `blobs/` sous son empreinte n’est pas retéléchargé.

**Plusieurs niveaux** : chacun peut être téléchargé et garde son état dans la liste (« Téléchargé », « Utilisé »,
« Conseillé », taille, version). On passe de l’un à l’autre par « Utiliser », sans rien retélécharger ni redémarrer
Alfred : le moteur de la voix est refait et le processus de dictée relancé avec le nouveau modèle. « Supprimer », après
confirmation, efface le fichier du niveau dans toutes les révisions du cache, et son contenu (`blobs/`) si plus rien
ne le désigne ; les autres niveaux restent. Supprimer le niveau de la dictée l’arrête jusqu’à un autre choix. Un
niveau en cours de téléchargement ne se supprime pas.

**Fichier existant** : la dernière ligne garde le réglage d’avant, un fichier GGUF, ou ggml de Whisper, indiqué à la
main. L’indiquer, ou cliquer « Utiliser » quand un niveau est choisi, le remet à la place du niveau.

**Processus de dictée** : Alfred relance son propre exécutable (`--transcribe-worker`, `voice/stt_worker.rs`), qui
garde le modèle chargé. Il calcule sur la carte graphique : Metal sur Mac Apple Silicon, Vulkan sous Windows x64 (NVIDIA,
AMD, Intel). Sans pilote, ou sous Linux, il calcule sur le processeur. S’il tombe, Alfred le relance sur le processeur
seul et refait la transcription une fois. Une transcription provisoire abandonnée est annulée : la finale n’attend pas.

**Compiler** : cargo compile le moteur. Il faut CMake (Mac : `brew install cmake`) et, sous Windows, le SDK Vulkan
(vulkan.lunarg.com). Sous Windows, `build.rs` copie ses DLL dans `src-tauri/transcribe-libs/`, que l’installeur pose à
côté de l’exécutable.

### Recherche par le sens : e5

Sur Mac et sous Windows x64, e5 calcule avec ggml (`crates/qwentts-sys/laya/e5.cpp`) dans un processus à part
(`--embed-worker`) : carte graphique (Metal, Vulkan), sinon processeur. Après une panne, le lot est refait au cran
suivant, et pour finir avec candle dans Alfred. Les vecteurs sont ceux de candle (1 − cosinus < 0,00001, test
`ggml_gives_the_vectors_of_candle`) : un index déjà calculé reste valable.

### Décisions : Laya

Sur Mac, Laya calcule dans Alfred avec candle (Metal). Sous Windows x64, il calcule avec ggml
(`crates/qwentts-sys/laya`, la bibliothèque de la voix) dans un processus à part (`--decide-worker`) : sur la carte
graphique par Vulkan, sinon sur le processeur. Après une panne, il passe au cran suivant, et pour finir à candle dans
Alfred. Écart avec le paquet Python : 0,007 au plus sur la carte graphique, 0,00005 sur le processeur (test de référence,
Mac).

### Séparation des voix : Nemotron remplace pyannote, tout seul

Un poste qui sépare déjà les voix reçoit Nemotron-3-Diarization (104 Mo) en arrière-plan, une minute après le démarrage
d’Alfred, une fois par lancement. L’ancien modèle sert pendant ce temps. L’empreinte d’une voix (WeSpeaker) ne change
pas : les personnes déjà nommées restent reconnues. Une panne va au journal d’Alfred, et le prochain lancement réessaie.
Si Nemotron ne se charge pas, la méthode d’avant reprend. Un poste sans séparation des voix ne télécharge rien tout seul.

Le calcul se fait sur le processeur, avec 4 fils au plus. Sur Mac : 480 s de son en 14 s par piste.

### Recherche par le sens : EmbeddingGemma remplace bge-m3, tout seul

Un poste qui cherche déjà par le sens avec bge-m3 ou multilingual-e5-small reçoit EmbeddingGemma (318 Mo) en
arrière-plan, deux minutes après le démarrage. L’index se refait ensuite une fois, en arrière-plan. Pendant ce temps,
l’ancien index répond avec l’ancien modèle et suit les lignes modifiées ; il est effacé quand le nouveau est complet.
Un calcul interrompu reprend où il en était. Si EmbeddingGemma ne se charge ni sur la carte graphique ni sur le
processeur, le modèle d’avant reprend. Un poste sans recherche par le sens ne télécharge rien tout seul.

Alfred n’efface jamais seul le modèle d’avant (2,3 Go pour bge-m3) : le cache de Hugging Face peut servir à d’autres
programmes. Quand ni l’espace ouvert ni la mémoire ne le lisent plus, « Libérer… », dans Réglages › Modèles ›
Voir, entendre, chercher, le propose.

**Licence.** EmbeddingGemma suit les [conditions d’utilisation de Gemma](https://ai.google.dev/gemma/terms) (version du
1er avril 2026) et la [liste des usages interdits](https://ai.google.dev/gemma/prohibited_use_policy) (21 février 2024),
lues le 2026-12-23 :

- L’usage au travail est permis. Se servir du modèle vaut acceptation, pour soi et pour son entreprise.
- Chaque poste télécharge le modèle depuis Hugging Face. Le dépôt et l’application ne contiennent pas le modèle. Livrer
  le modèle avec Alfred serait une distribution (§ 3.1) : il faudrait joindre les conditions, un fichier « Notice » et
  reprendre les usages interdits dans nos conditions.
- Usages interdits qui peuvent concerner un module : suivre des personnes sans leur accord, traiter des données
  personnelles sensibles sans les droits nécessaires, décider automatiquement en matière d’emploi, de santé, de finance
  ou de droit. Alfred n’en fait rien : le modèle sert seulement à chercher. L’utilisateur répond de son usage.

Gemma is provided under and subject to the Gemma Terms of Use found at gemma.ai/resources/terms.

Mesuré sur `docs/bancs/recherche.json` : le bon document en tête 89 % des fois (bge-m3 : 75 %), dans les trois premiers
95 % (87 %). Sur `docs/bancs/memoire.json` : la bonne note en tête 65 fois sur 81 (61).

### Aiguilleur de la pastille : Laya 0.5, téléchargé tout seul

Écart voulu à « téléchargé à la demande », demandé par Alexandre (2026-12-22) : l’aiguilleur doit servir sans
manipulation. Quand le modèle manque, Alfred le télécharge en arrière-plan, une fois par lancement : au premier usage de
la pastille, ou 20 s après le démarrage si la pastille est affichée (`learned/model.rs`, `ensure`). Un modèle installé
n’est jamais mis à jour tout seul. Une panne se montre une fois dans la pastille, comme une erreur, et ne bloque rien :
Alfred traite les demandes comme avant, et réessaie au lancement suivant. Même source, même empreinte et même cache que
les autres modèles. Mesuré sur le Mac d’Alexandre : 858 Mo en 18 s (environ 48 Mo/s) ; compter 1 à 2 min sur une
connexion à 100 Mbit/s. La ligne de Réglages viendra avec la maquette (`docs/maquettes/aiguilleur.html`).

### Voix d’Alfred : Qwen3-TTS

La voix est calculée par **qwentts.cpp** (MIT), dont les sources figées sont dans `src-tauri/crates/qwentts-sys` (avec
leur ggml). Ni Python ni uv. « Télécharger » prend le modèle 0.6B en 8 bits et son codec (Apache 2.0) par le même code
que les autres modèles ; tant qu’ils manquent, la voix du système parle.

**Sans carte graphique**, une phrase courte demande plus de 80 s de calcul. La voix du système est alors le réglage de
départ et le modèle conseillé (`voice/graphics.rs`). Sous Windows, il faut une carte avec 3 Go de mémoire à elle (lue par
DXGI) ; une puce intégrée au processeur ne compte pas : sa vitesse n’est pas mesurée. Un choix déjà fait ne change jamais :
la voix d’Alfred déjà téléchargée, ou demandée dans Réglages › Modèles › Voir, entendre, chercher, reste choisie.

**Processus de la voix** : l’exécutable d’Alfred relancé (`--speech-worker`, `voice/speech_worker.rs`). Il clone la voix
de l’enregistrement (WAV), calcule les phrases d’avance et les joue au fil du calcul, converties au taux du haut-parleur.
Carte graphique : Metal sur Mac Apple Silicon, Vulkan sous Windows x64. S’il tombe, il est relancé sur le processeur
seul ; chaque phrase y est dite une fois calculée en entier. Ailleurs (Linux, Windows ARM), la voix d’Alfred n’existe pas.

**Deux ggml** : la dictée et la voix embarquent chacune le leur. Sur Mac, ceux de la voix sont cachés (`ld -r`, seuls
les symboles `qt_*` sortent). Sous Windows, la voix est dans `qwen/qwen-vulkan.dll` et `qwen/qwen-cpu.dll`, chargées à
l’exécution : sans Vulkan, la seconde sert.

## Lecture des images (OCR)

`documents.extractText` et `documents.ocr` lisent le texte des images et des pages de PDF scannés avec **PP-OCRv6
small** de PaddleOCR (Apache 2.0) : un modèle détecte les lignes, un second les lit (50 langues, français compris). Ce
sont les fichiers ONNX officiels de PaddlePaddle sur Hugging Face (`inference.onnx`, et `inference.yml` qui porte le
dictionnaire des caractères), téléchargés par le même code que les autres modèles (source, jeton, cache, empreinte).

Alfred les exécute avec ONNX Runtime (crate `ort`, lié dans l’exécutable) par la crate `oar-ocr`, dans un processus à
part (`--ocr-worker`, `ocr.rs`) qui garde le modèle chargé et qu’Alfred relance une fois s’il tombe. Les pages d’un PDF
y sont rendues en images à 200 ppp par hayro (Rust pur).

**Choix mesurés** sur M5 Pro, une facture A4 à 200 ppp :

| Modèle | Taille | Processeur | CoreML |
| --- | --- | --- | --- |
| PP-OCRv6 small (retenu) | 30 Mo | 0,24 s | 0,30 à 0,64 s |
| PP-OCRv6 medium | 133 Mo | 1,1 s | 2,3 à 3,8 s |

Small lit ce document aussi bien que medium. Le calcul se fait sur le **processeur**, sur Mac comme sous Windows : les
tailles d’image variables de ces modèles empêchent CoreML de compiler une fois pour toutes, et il est plus lent.
DirectML n’a pas été mesuré ; il n’est pas activé.

**Compiler** : `ort` télécharge au build la bibliothèque statique d’ONNX Runtime (cdn.pyke.io) ; il faut le réseau à la
première compilation.

## Compréhension des images

`vision.describe` et `vision.ask` décrivent une image ou répondent à une question dessus (photo, schéma, graphique,
capture d’écran). `documents.extractText` s’en sert pour une image presque sans texte : sa description entre dans le
texte, et l’image se retrouve par la recherche.

| Modèle | Dépôt | Taille | Licence |
| --- | --- | --- | --- |
| Qwen3-VL 4B (conseillé) | `Qwen/Qwen3-VL-4B-Instruct-GGUF` | 3,1 Go | Apache 2.0 |
| Qwen2.5-VL 7B | `ggml-org/Qwen2.5-VL-7B-Instruct-GGUF` | 5,6 Go | Apache 2.0 |
| Qwen2.5-VL 3B | `ggml-org/Qwen2.5-VL-3B-Instruct-GGUF` | 3,1 Go | Qwen Research, **usage non commercial** |

Chaque modèle a deux fichiers : le modèle de langue en Q4_K_M et son projecteur d’images (`mmproj`) en f16.
Changer le modèle conseillé : `DEFAULT_LEVEL` et l’ordre de `LEVELS` dans `vision.rs`.

**Moteur** : llama.cpp v1.1.1 et libmtmd (MIT), dont les sources sont dans `src-tauri/crates/llamavl-sys`, appelés
par une petite API C (`vl_*`). Le calcul se fait dans un processus à part (`--vision-worker`), lancé à la première
image et arrêté après 5 minutes sans usage : il rend sa mémoire. Carte graphique : Metal sur Mac Apple Silicon,
Vulkan sous Windows x64 ; s’il tombe, il est relancé sur le processeur seul. Ailleurs (Linux, Windows ARM), seul un
service distant fait ce travail.

**Mesures** (M5 Pro, 24 Go, Metal ; une page de journal scannée) :

| Modèle | Chargement | Description | Mémoire (empreinte) |
| --- | --- | --- | --- |
| Qwen3-VL 4B | 0,9 s (6,7 s au premier chargement à froid) | 4,9 s (300 jetons d’image, 400 de réponse) | 1,8 Go |
| Qwen2.5-VL 3B | 6,7 s à froid | 3,5 s (391 jetons d’image, 178 de réponse) | 1,8 Go |

**Service distant** : la capacité « Compréhension des images » des capacités d’IA (`ai_providers.rs`) : le service de
l’utilisateur, celui d’un module ou le service IA d’Alfred, au format OpenAI (`POST …/chat/completions`, image en
data URI). Le service choisi passe avant le modèle local.

**Cache** : chaque description est gardée dans `<données d’Alfred>/cache/vision`, par empreinte de l’image et par
modèle. Une image déjà décrite ne l’est pas deux fois.

**Deux ggml de plus** : sur Mac, les bibliothèques sont fondues en un objet qui n’exporte que `vl_*` (`ld -r`), et la
classe Objective-C de Metal est renommée. Sous Windows, `vl/vl-vulkan.dll`, sinon `vl/vl-cpu.dll`, chargées à
l’exécution.

## Erreurs

| Message | Cause |
| --- | --- |
| « … est injoignable » | adresse fausse, réseau, proxy |
| « … refuse l’accès (401 / 403) : jeton manquant ou refusé » | jeton absent, expiré ou sans droit sur le dépôt |
| « … absent de … (404) » | le miroir n’a pas ce modèle ou ce fichier |
| « le certificat de … est refusé » | certificat de l’entreprise non installé sur le poste |
| « … n’a pas répondu comme un dépôt Hugging Face » | l’adresse ne mène pas à l’API `huggingfaceml` |
| « le fichier … n’a pas l’empreinte que la source annonce : fichier écarté » | téléchargement abîmé : réessayer |
| « le fichier … est incomplet (… octets sur …) : fichier écarté » | téléchargement tronqué : réessayer |
| « la version … du modèle … n’est pas prise en charge par cette version d’Alfred » | la dernière révision a changé de format : mettre à jour Alfred |
| « le modèle … n’est pas téléchargé » | niveau choisi absent du cache : Réglages › Modèles › Voir, entendre, chercher |
| « La lecture du texte des images (OCR) n’est pas encore installée » | modèle de l’OCR absent : Réglages › Modèles › Voir, entendre, chercher |
| « La compréhension des images n’est pas installée » | ni modèle local ni service : Réglages › Modèles › Voir, entendre, chercher |
| « le moteur de dictée s’est arrêté (…) » | il est retombé sur le processeur après relance : niveau plus léger, ou modèle à télécharger à nouveau |
