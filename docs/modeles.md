# Modèles locaux : source, cache et Artifactory

Plusieurs fonctions d’Alfred calculent sur l’ordinateur avec un modèle téléchargé une seule fois, à la demande :

| Rubrique | Modèle | Taille | Téléchargé par |
| --- | --- | --- | --- |
| Recherche par le sens (Réglages → Général) | `intfloat/multilingual-e5-small` | 470 Mo | Alfred |
| Décisions locales, `ai.decide` (Réglages → Général) | `convaiinnovations/laya-multilingual` | 647 Mo | Alfred |
| Dictée (Réglages → Voix) | `handy-computer/*-gguf` et `ggerganov/whisper.cpp`, un fichier par modèle | 74 Mo à 2,9 Go | Alfred |
| Voix d’Alfred (Réglages → Voix) | Qwen3-TTS (`mlx-community/…` sur Mac, `Qwen/…` ailleurs) | ≈ 1 à 4 Go | Python |

Tous passent par la même **source des modèles** (ci-dessous) : Hugging Face, ou le miroir de l’entreprise.

## Révision

Alfred prend la **dernière révision**, celle que la source annonce pour `main` : la dernière version publiée sur
huggingface.co, ou l’identifiant que renvoie un miroir (Artifactory ignore la révision demandée et annonce un
identifiant à lui, qui n’existe pas sur huggingface.co). Une fois tous les fichiers en place, la révision est notée
dans le cache (`refs/main`, comme Python) : c’est la révision installée, affichée discrètement dans Réglages → Général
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

1. **Réglages → Général → Source des modèles**, « Miroir de l’entreprise » : l’adresse saisie ;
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

- **Avec le réglage** (conseillé sur Mac) : Réglages → Général → Source des modèles → Modifier…, « Miroir de
  l’entreprise », l’adresse ci-dessus, et le jeton d’identité Artifactory si le dépôt en demande un.
- **Avec les variables** : `HF_ENDPOINT` (et `HF_TOKEN`), comme pour Python. Sur Mac, une application ouverte depuis le
  Dock ou le Finder ne voit pas les variables du terminal (`~/.zshrc`) : elles ne s’appliquent que si Alfred est
  lancé depuis ce terminal, d’où le réglage. Sous Windows, une variable d’utilisateur (Paramètres → Variables
  d’environnement) s’applique à Alfred au prochain lancement.

## Voix

### Dictée

Réglages → Voix → Dictée propose des modèles de Hugging Face, chacun avec sa taille et ce qu’il apporte. Tous
comprennent le français. Alfred les lit avec **transcribe.cpp** (crate `transcribe-cpp`, le moteur de Handy, MIT).

| Modèle | Dépôt | Taille | Licence |
| --- | --- | --- | --- |
| Parakeet Ultra (conseillé) | `handy-computer/parakeet-ultra-gguf` | 706 Mo | CC BY 4.0 (moondream, d’après NVIDIA) |
| Parakeet V3 | `handy-computer/parakeet-tdt-0.6b-v3-gguf` | 705 Mo | CC BY 4.0 (NVIDIA) |
| Qwen3-ASR 0.6B | `handy-computer/Qwen3-ASR-0.6B-gguf` | 811 Mo | Apache 2.0 |
| Whisper tiny à large-v3 | `ggerganov/whisper.cpp` (`ggml-<niveau>.bin`) | 74 Mo à 2,9 Go | MIT |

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

**Fichier existant** : la dernière ligne garde le réglage d’avant, un fichier GGUF, ou ggml de Whisper, indiqué à la main (ou repris
d’Argos). L’indiquer, ou cliquer « Utiliser » quand un niveau est choisi, le remet à la place du niveau.

**Processus de dictée** : Alfred relance son propre exécutable (`--transcribe-worker`, `voice/stt_worker.rs`), qui
garde le modèle chargé. Il calcule sur la carte graphique : Metal sur Mac Apple Silicon, Vulkan sous Windows x64 (NVIDIA,
AMD, Intel). Sans pilote, ou sous Linux, il calcule sur le processeur. S’il tombe, Alfred le relance sur le processeur
seul et refait la transcription une fois. Une transcription provisoire abandonnée est annulée : la finale n’attend pas.

**Compiler** : cargo compile le moteur. Il faut CMake (Mac : `brew install cmake`) et, sous Windows, le SDK Vulkan
(vulkan.lunarg.com). Sous Windows, `build.rs` copie ses DLL dans `src-tauri/transcribe-libs/`, que l’installeur pose à
côté de l’exécutable.

### Voix d’Alfred : Qwen3-TTS

Le modèle est téléchargé par le programme Python de la voix (`voice/qwen_worker.py`), avec la bibliothèque Python de
Hugging Face (`load` de mlx-audio sur Mac Apple Silicon, `from_pretrained` de qwen-tts ailleurs), au premier
chargement. Alfred le lance avec les variables déduites de la source des modèles, même ouvert depuis le Dock ou le
menu Démarrer :

| Variable | Valeur |
| --- | --- |
| `HF_ENDPOINT` | l’adresse du réglage ou de `HF_ENDPOINT` ; absente pour huggingface.co par défaut |
| `HF_TOKEN` | le jeton qu’Alfred enverrait (réglage, puis `HF_TOKEN`) ; sinon Python lit le fichier de `huggingface-cli login` |
| `HF_HOME` | le dossier du cache d’Alfred (sauf si `HF_HUB_CACHE` est déjà fixé) : un seul cache pour tous |
| `HF_HUB_ETAG_TIMEOUT`, `HF_HUB_DOWNLOAD_TIMEOUT` | 86400 avec un miroir, qui peut mettre longtemps à répondre la première fois |
| `SSL_CERT_FILE`, `REQUESTS_CA_BUNDLE`, `CURL_CA_BUNDLE` | `certificats/racines-du-systeme.pem` du dossier d’Alfred (sauf si déjà fixées) |
| `ALFRED_CA_BUNDLE` | le même fichier, pour que le programme le reconnaisse |

**Certificats** : Python ne lit pas le Trousseau ni le magasin de Windows ; avec ses seules autorités (certifi), il
refuse un miroir signé par l’autorité d’une entreprise (« CERTIFICATE_VERIFY_FAILED … self-signed certificate in
certificate chain »). Deux défenses, sans jamais désactiver la vérification :

1. `truststore` (installé avec la voix, version figée, publié depuis `github.com/sethmlarson/truststore` avec
   attestation de provenance sur PyPI) : `truststore.inject_into_ssl()` au tout début du programme, avant toute
   connexion. requests, urllib3 et httpx font alors vérifier chaque certificat par le système lui-même. Le
   programme retire les variables ci-dessus qui désignent le fichier d’Alfred.
2. En secours, pour une voix installée avant `truststore` : Alfred écrit à chaque lancement les racines du système
   (rustls-native-certs, y compris l’autorité de l’entreprise) dans `racines-du-systeme.pem` et y pointe Python.

Un certificat refusé est dit en français : « le certificat de <hôte> n’est pas reconnu … », la cause TLS étant
retrouvée sous l’erreur vague de huggingface_hub. L’installation passe aussi par les certificats du système
(`UV_SYSTEM_CERTS`, `UV_NATIVE_TLS` pour uv).

Le jeton n’apparaît dans aucun journal : la sortie d’erreur du programme est ignorée et la structure qui le porte le
masque à l’affichage.

Un miroir qui annonce sa propre révision est géré par la bibliothèque Python : elle demande la liste des fichiers à
cette révision puis chaque fichier à `resolve/<révision annoncée>/…`, et range le tout sous
`snapshots/<révision annoncée>`. Vérifié sur un faux miroir avec la bibliothèque de mlx-audio (`huggingface_hub`
2.4). Attention : depuis la version 1.0, cette bibliothèque liste les fichiers par
`GET <source>/api/models/<dépôt>/tree/<révision>?recursive=true`, et non plus par la liste de `revision/main` qu’emploie
Alfred. Un miroir qui ne sert pas `/tree/` fait échouer le premier chargement de la voix (« Cannot find an appropriate
cached snapshot folder ») ; un modèle déjà dans le cache reste lu.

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
| « le modèle … n’est pas téléchargé » | niveau choisi absent du cache : Réglages → Voix, Télécharger |
| « Qwen : le certificat de … n’est pas reconnu » | Python refuse l’autorité du miroir : certificat de l’entreprise absent du système |
| « le moteur de dictée s’est arrêté (…) » | il est retombé sur le processeur après relance : niveau plus léger, ou modèle à télécharger à nouveau |
