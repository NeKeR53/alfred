# Capacités d’IA : local, service d’Alfred ou service distant

Alfred se sert de plusieurs modèles d’IA. Chacun est une **capacité**. Chaque capacité tourne à l’un de ces endroits :

- **le service IA d’Alfred** : le service de l’entreprise, fourni avec l’application. L’utilisateur ne saisit rien ;
- **sur cet ordinateur** : un modèle téléchargé une seule fois par la source des modèles (voir [modeles.md](modeles.md)) ;
- **mon propre service** : un service compatible OpenAI choisi par l’utilisateur (adresse, modèle, clé API).

Le code est dans `src-tauri/src/ai_providers.rs`. L’écran est dans Réglages → Agent, section « Modèles d’IA »
(`src/features/space/AiProvidersSection.tsx`).

| Capacité (`Capability`) | Identifiant | Modèle local | Point d’appel |
| --- | --- | --- | --- |
| Recherche par le sens | `embeddings` | bge-m3 | `module_semantic.rs` (`POST /embeddings`) |
| Transcription de la parole | `transcription` | Whisper, Parakeet (onglet Voix) | `voice/service.rs` (`POST /audio/transcriptions`) |
| Voix | `speech` | voix d’Alfred, voix du système | `voice/service.rs` (`POST /audio/speech`, PCM 24 kHz) |
| Reconnaissance des locuteurs | `diarization` | à venir (branche `claude/reunions`) | réunions (`diarize`) |
| Lecture des images (OCR) | `ocr` | PP-OCRv6 | `ocr.rs` (`POST /chat/completions` avec l’image) |
| Compréhension des images | `vision` | à venir (branche `claude/vision-qwen`) | vision (`chat` avec une image) |
| Modèle de langage | `llm` | aucun pour l’instant | `chat` |
| Décisions | `decisions` | Laya | `decisions.rs` (`POST /chat/completions`, réponse JSON) |

### Modèles locaux à venir : fait par la branche de la capacité

Deux capacités reçoivent leur modèle local par leur propre branche. Cette branche-ci ne touche pas à leurs lignes de
`src-tauri/src/ai_providers.rs` (`Capability::has_local`, `local_ready`), pour que la fusion reste sans conflit.

- `diarization` : fait par la branche `claude/reunions`, avec `crate::meetings::diarize::installed(state)`.
- `vision` : fait par la branche `claude/vision-qwen`, avec `crate::vision::model_status(state)`.

Chaque branche retire sa capacité de la liste « sans modèle local » de `has_local` et lui donne son bras dans
`local_ready`. Les réunions et la vision appellent ensuite `resolve_for_module(.., capacité, module)` : `Local` garde
leur modèle ; `Managed` ou `Remote` appellent `ai_providers::diarize` ou `ai_providers::chat` avec l’image.

## Ordre de résolution

Pour une capacité, sans module (`resolve`, `resolve_blocking`) :

1. le choix global de l’utilisateur, s’il en a fait un : « Sur cet ordinateur » ou « Mon propre service » ;
2. sinon, « Automatique » (le défaut) : le service IA d’Alfred, s’il propose la capacité et que sa clé est là ;
3. sinon, le local. Si le modèle local manque, le point d’appel garde son message d’installation.

Pour une capacité demandée par un module (`resolve_for_module`) :

1. le choix de l’utilisateur pour ce module (`ai.module.<module>.<capacité>`) ;
2. le choix global de l’utilisateur (local ou son service) ;
3. le service IA d’Alfred ;
4. le modèle local, s’il est installé ;
5. le service par défaut du module (`ai[].default` de `module.json`) ;
6. sinon, l’erreur « à configurer » : `AppError` avec `detail.code = "ai-setup"`, `detail.module`,
   `detail.capability`. L’interface en fait une invitation à la configuration du module. Jamais un échec silencieux.

La recherche par le sens a un seul index par espace : elle suit toujours le réglage global, jamais celui d’un module.

## Brancher une capacité (réunions, vision, PaddleOCR…)

```rust
use crate::ai_providers::{self, Capability, ChatMessage, ChatOptions};

// Dans une commande asynchrone, pour la page d’un module :
let provider = ai_providers::resolve_for_module(&state, Capability::Vision, &subject.module).await?;
match provider.remote() {
    // Le service de l’utilisateur, celui d’Alfred ou celui du module : aucun téléchargement.
    Some(remote) => {
        let message = ChatMessage::user_with_image("Décris cette slide.", "image/png", png);
        let text = ai_providers::chat(remote, &[message], ChatOptions::default()).await?;
    }
    // Le code local de la capacité.
    None => { /* modèle local */ }
}
```

- Dans un fil bloquant (`spawn_blocking`) : `resolve_blocking`, `resolve_for_module_blocking`, et
  `ai_providers::block_on(…)` pour appeler le client. Jamais `resolve_blocking` sur un fil asynchrone : le trousseau
  peut attendre l’accord de l’utilisateur.
- Clients : `embed(remote, textes)`, `transcribe(remote, wav, langue)` (texte et passages), `diarize(remote, wav,
  langue)` (passages avec `speaker`), `speak(remote, texte)` (audio mono), `chat(remote, messages, options)`
  (`ChatMessage::user_with_image` envoie l’image en data URI ; `options.json` demande un objet JSON), `json_in`
  (l’objet JSON d’une réponse), `wav_bytes(échantillons, fréquence)`.
- `diarize` lit toute réponse avec `segments[].speaker` : `diarized_json` d’OpenAI (`gpt-4o-transcribe-diarize`)
  comme un petit serveur maison (pyannote derrière une route compatible).
- Délais bornés : 15 s pour un essai, 60 s pour des vecteurs ou une voix, 120 s pour une réponse, 180 s pour un audio.
- Messages d’erreur en français : certificat refusé, injoignable, 401/403 (clé), 404 (adresse ou modèle), 429, délai.

### Déclarer le modèle local

Un modèle local se décrit par un `ModelSpec` (`model_files.rs`) : dépôt Hugging Face, fichiers, révision d’avant. Il
se télécharge par `model_files::fetch`, depuis la source des modèles (Hugging Face ou le miroir de l’entreprise), avec
la vérification des empreintes. Voir `ocr.rs` (`DETECTION`, `RECOGNITION`) pour un exemple complet : état
(`model_status`), téléchargement (`download`), commandes `<capacité>.model` et `<capacité>.download`.

Une capacité qui gagne un modèle local :

1. `Capability::has_local` la compte ;
2. `local_ready` dit quand il est prêt ;
3. `module_steps` (`localInstallable`) et `AiNeedStep.tsx` (`DOWNLOADS`) proposent son téléchargement.

## Modules : déclarer une capacité IA

Dans `module.json` :

```json
{
  "ai": [
    {
      "capability": "transcription",
      "required": true,
      "label": "Transcription des réunions",
      "help": "Pour écrire le compte rendu.",
      "default": { "baseUrl": "https://ia.editeur.example/v1", "model": "whisper-large-v3", "auth": "none" }
    }
  ]
}
```

- `required` (défaut `true`) : la configuration du module reste incomplète tant que la capacité ne tourne pas.
- `default` : le service proposé par l’éditeur, en dernier recours. `auth: "none"` est recommandé : un proxy de
  l’éditeur, sans clé dans le module, qui gère son quota.
- `auth: "publisher-key"` avec `key` : accepté, mais **la clé est lisible par toute personne qui installe le
  module**. La configuration du module affiche un avertissement à l’éditeur (`warnings` de `modules.setup`). Préférer
  le service IA d’Alfred ou un proxy sans clé.

La configuration du module (`modules.setup`, `aiSteps`) montre une étape par capacité qui ne tourne pas. Elle propose :
télécharger le modèle local, utiliser le service de l’éditeur, ou « Mon propre service » (essayé avant d’être
enregistré). Quand le service IA d’Alfred couvre la capacité, l’étape n’apparaît pas : il n’y a rien à demander. Le
choix est rangé par module (`ai.module.<module>.<capacité>`, clé au trousseau `ai-module-<module>-<capacité>`) et se
change ensuite depuis la configuration du module.

## Livrer Alfred avec le service IA de l’entreprise

L’entreprise expose ses API d’IA (transcription, OCR, locuteurs, vision, LLM…) sur un service compatible OpenAI. Alfred
est livré avec l’accès, par une **clé d’application** : l’utilisateur n’a rien à saisir. Il peut toujours choisir
son propre service ou le local dans Réglages, puis revenir à « Automatique ».

La configuration vient du déploiement, **jamais du dépôt**. La première source qui donne une adresse l’emporte :

1. variables d’environnement au lancement ;
2. fichier `ALFRED_AI_SERVICE_CONFIG`, sinon `ai-service.json` dans le dossier de données d’Alfred, sinon à côté de
   l’exécutable (dans `Alfred.app/Contents/Resources` sur Mac) ;
3. variables d’environnement lues **au build** (`build.rs` les déclare ; la clé est alors dans le binaire).

Sans adresse, il n’y a pas de service : Alfred fonctionne en local, comme avant.

Fichier `ai-service.json` d’exemple (ignoré par git) :

```jsonc
{
  // Nom montré à l’utilisateur.
  "name": "Service IA de l’entreprise",
  // Adresse compatible OpenAI, avec ou sans /v1.
  "baseUrl": "https://ia.entreprise.example/v1",
  // Clé d’application. Copiée au trousseau au lancement, jamais affichée ni journalisée.
  "key": "…",
  // "app-key" (défaut) ou "none" (service sans clé, derrière le réseau de l’entreprise).
  "auth": "app-key",
  // Modèle à demander par capacité. Une capacité absente n’est pas proposée par le service.
  "models": {
    "transcription": "whisper-large-v3",
    "diarization": "pyannote-3.1",
    "ocr": "paddleocr-vl",
    "vision": "qwen2.5-vl-7b",
    "llm": "mistral-small",
    "embeddings": "bge-m3"
  },
  // Voix de la synthèse, si le service la propose (capacité "speech").
  "voice": ""
}
```

Le fichier réel ne contient pas de commentaires (JSON strict).

Mêmes réglages par variables : `ALFRED_AI_SERVICE_URL`, `ALFRED_AI_SERVICE_KEY`, `ALFRED_AI_SERVICE_NAME`,
`ALFRED_AI_SERVICE_AUTH`, `ALFRED_AI_SERVICE_VOICE`, et `ALFRED_AI_SERVICE_MODELS` sous la forme
`transcription=whisper-large-v3,ocr=paddleocr-vl`.

Builder Alfred avec la clé (sur la machine de build, jamais dans un fichier du dépôt) :

```bash
ALFRED_AI_SERVICE_URL=https://ia.entreprise.example/v1 \
ALFRED_AI_SERVICE_KEY="$(cat ~/secrets/alfred-ai-key)" \
ALFRED_AI_SERVICE_MODELS="transcription=whisper-large-v3,ocr=paddleocr-vl,diarization=pyannote-3.1" \
pnpm tauri build
```

Au lancement, la clé est copiée au trousseau (`ai-service-key`, avec l’adresse qu’elle accompagne) ; Alfred la lit
ensuite là, et ne l’envoie qu’à l’hôte de cette adresse.

**Risque** : une clé livrée avec l’application se lit par toute personne qui a l’application (dans le binaire, le
fichier ou le trousseau). Le service doit donc :

- limiter la clé par un quota (par jour, par poste si possible) ;
- permettre de la renouveler sans attendre : une nouvelle version d’Alfred, ou un nouveau `ai-service.json`, la
  remplace au lancement suivant ;
- ne donner accès qu’aux modèles d’IA, jamais à d’autres données.

Alfred ne chiffre pas la clé avec une clé cachée dans l’application : ce serait une fausse sécurité. L’interface
d’authentification (`service_auth`) est prête pour un autre mode (compte de l’entreprise) si le service en propose un.

## Clés et vie privée

- Clés au trousseau : `ai-provider-<capacité>` (mon service), `ai-module-<module>-<capacité>` (mon service pour un
  module), `ai-service-key` (service d’Alfred). Jamais renvoyées à l’interface (seulement `hasKey`), jamais dans un
  journal ni un message d’erreur : un message du service qui la citerait en est nettoyé.
- Une clé ne part qu’à l’hôte de son adresse : les redirections ne sont pas suivies.
- En distant, les données (texte, audio, images) quittent l’ordinateur pour ce service. En local, rien ne part.

## Commandes

| Commande | Rôle |
| --- | --- |
| `ai.providers` | État de chaque capacité : mode, service de l’utilisateur, `hasKey`, ce qui sert (`effective`), service d’Alfred, modèle local. |
| `ai.setProvider` | Choix global : `{ capability, mode: "auto" \| "local" \| "remote", remote: { baseUrl, model, voice }, key }`. `key` absente : inchangée ; vide : effacée. |
| `ai.setModuleProvider` | Choix pour un module : `{ module, capability, mode: "auto" \| "local" \| "remote" \| "publisher", remote, key }`. Rend ses étapes. |
| `ai.testProvider` | Essai : `GET /models`, sinon un petit appel de la capacité. Valeurs de l’écran essayées avant l’enregistrement. |

## Tests

`cargo test --lib ai_providers` : faux serveurs HTTP locaux (réponse, 401 sans fuite de clé, serveur qui ne répond
jamais, port fermé), formats (vecteurs, transcription, locuteurs, voix PCM et WAV, image en data URI), résolution
(module, utilisateur, service d’Alfred, éditeur, rien d’utilisable). Côté interface : `AiProvidersSection.test.tsx`
et `AiNeedStep.test.tsx` (le cœur qui ne répond jamais n’empêche pas l’affichage).

Non vérifié par les tests : un vrai service (OpenAI, vLLM, le service de l’entreprise), et Windows.
