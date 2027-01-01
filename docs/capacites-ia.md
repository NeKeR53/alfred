# Capacités d’IA : local, service d’Alfred ou service distant

Alfred se sert de plusieurs modèles d’IA. Chacun est une **capacité**. Chaque capacité tourne à l’un de ces endroits :

- **le service IA d’Alfred** : le service de l’entreprise, fourni avec l’application. L’utilisateur ne saisit rien ;
- **sur cet ordinateur** : un modèle téléchargé une seule fois par la source des modèles (voir [modeles.md](modeles.md)) ;
- **mon propre service** : un service compatible OpenAI choisi par l’utilisateur (adresse, modèle, clé API).

Le code est dans `src-tauri/src/ai/ai_providers.rs` (où tourne chaque capacité) et `src-tauri/src/ai/ai_local.rs` (le
modèle local de chaque capacité, sous une seule forme). L’écran est la rubrique Réglages › **Modèles**
(`src/features/aiModels/`), et la page d’un module pour ses propres choix.

## La rubrique « Modèles »

1. **Répondre** : une carte par harnais, ses modèles, et ceux qui peuvent lire les données secrètes.
2. **Voir, entendre, chercher** : une ligne par travail, avec sa place (« Sur cet ordinateur » ou « En ligne ») et son
   modèle. « En ligne » ne remplace « ici » qu’après un essai réussi. Une clé connue n’est pas redemandée. La liste des
   modèles d’un service (`ai.listModels`) se lit seulement sur demande.
3. **La place prise** : les modèles téléchargés, avec « Libérer… » pour ceux qui ne servent pas, dont l’ancien modèle de
   la recherche par le sens une fois l’index refait. Puis d’où viennent les modèles.

Le choix d’un module est sur sa page (Réglages › Modules, `src/features/aiModels/moduleFeatures.tsx`) : « Comme
partout », « Conseillé » par le module, sur cet ordinateur ou en ligne.

L’écran n’a plus de réglage par défaut commun à tous les travaux. Le cœur lit encore `ai.provider.default` et la clé
`ai-provider-default` : un travail réglé ainsi garde sa place.

| Capacité (`Capability`) | Identifiant | Modèle local | Point d’appel |
| --- | --- | --- | --- |
| Recherche par le sens | `embeddings` | EmbeddingGemma | `module_semantic.rs` (`POST /embeddings`) |
| Transcription de la parole | `transcription` | Whisper, ou un fichier GGUF/ggml | `voice/service.rs` (`POST /audio/transcriptions`) |
| Voix | `speech` | voix d’Alfred, voix du système | `voice/service.rs` (`POST /audio/speech`, PCM 24 kHz) |
| Reconnaissance des locuteurs | `diarization` | à venir (branche `claude/reunions`) | réunions (`diarize`) |
| Lecture des images (OCR) | `ocr` | PP-OCRv6 | `ocr.rs` (`POST /chat/completions` avec l’image) |
| Compréhension des images | `vision` | à venir (branche `claude/vision-qwen`) | vision (`chat` avec une image) |
| Modèle de langage | `llm` | aucun pour l’instant | `chat` |
| Décisions | `decisions` | Laya | `decisions.rs` (`POST /chat/completions`, réponse JSON) |

La voix ne lit jamais toute une réponse d’agent : après une demande dite, elle dit la phrase que l’agent marque dans sa
réponse (`<say>…</say>`, ou `<say aloud>…</say>` quand l’utilisateur a demandé à l’entendre, AP-159) ou un résumé sûr
(`voice/reply.rs`, AP-11 de `docs/agents-et-pastille.md`).

### Modèles locaux à venir : fait par la branche de la capacité

Deux capacités reçoivent leur modèle local par leur propre branche. Cette branche-ci ne touche pas à leurs lignes de
`src-tauri/src/ai/ai_providers/` (`Capability::has_local` dans `capability.rs`, `local_ready` dans `local.rs`), pour que la fusion reste sans conflit.

- `diarization` : fait par la branche `claude/reunions`, avec `crate::meetings::diarize::installed(state)`.
- `vision` : fait par la branche `claude/vision-qwen`, avec `crate::vision::model_status(state)`.

Chaque branche retire sa capacité de la liste « sans modèle local » de `has_local` et lui donne son bras dans
`local_ready`. Les réunions et la vision appellent ensuite `resolve_for_module(.., capacité, module)` : `Local` garde
leur modèle ; `Managed` ou `Remote` appellent `ai_providers::diarize` ou `ai_providers::chat` avec l’image.

## Ordre de résolution

Pour une capacité, sans module (`resolve`, `resolve_blocking`, `decide_global`) :

1. le réglage de la fonctionnalité (`ai.provider.<capacité>`), s’il n’est pas « Comme le réglage par défaut » ;
2. sinon le réglage par défaut (`ai.provider.default`) : local, ou l’API par défaut avec le modèle choisi pour cette
   fonctionnalité (`defaultModel`) ;
3. sinon, le service IA d’Alfred, s’il propose la capacité et que sa clé est là ;
4. sinon, le local. Si le modèle local manque, le point d’appel garde son message d’installation.

Une API incomplète (sans adresse ou sans modèle) ne sert pas : la résolution passe au niveau suivant.

### Reprise des places (une fois)

Au premier démarrage qui la connaît, `ai_providers/upgrade.rs` écrit la place réelle de chaque fonctionnalité, dans
les mêmes clés :

- ici reste ici ; une API par défaut devient l’API de la fonctionnalité, avec la même adresse, le même modèle, la même
  voix et la même clé (`sharedKey` : la clé de l’hôte, commune ; la changer une fois la change partout) ;
- le service d’Alfred reste le service là où il servait ; une API incomplète devient « ici » et garde son adresse
  (sous un défaut « ici » imposé, elle reste telle quelle : le travail se fait déjà ici) ;
- le réglage par défaut passe à `here` : cet ordinateur, sans que personne l’ait imposé. Un service ajouté plus tard ne
  prend rien tout seul. Une fonctionnalité que personne n’a réglée reste sans choix : les modules gardent leur suite.

Les clés du trousseau s’écrivent d’abord, puis tous les réglages en une transaction, avec la trace `ai.upgrade` (les
anciennes valeurs y sont). Coupée avant, la reprise recommence au démarrage suivant. Trousseau fermé : rien ne change.

Pour une capacité demandée par un module (`resolve_for_module`, `decide_for_module`) :

1. le choix forcé de l’utilisateur pour ce module (`ai.module.<module>.<capacité>`) : local, une API, ou le service
   par défaut de l’éditeur ;
2. la recommandation du module (`ai[].recommended`), si elle est utilisable, sauf si l’utilisateur a choisi « Comme le
   réglage de la fonctionnalité ». Un service en ligne proposé par un module **nouveau** attend un clic (« Comme
   proposé par le module ») : `ai.modules.online` garde les services acceptés, par module, capacité et hôte. Les
   modules installés avant la reprise y sont déjà. En attendant : `waiting: true` dans l’étape du module, et la
   résolution passe à la suite ;
3. le réglage de la fonctionnalité, puis le réglage par défaut, puis le service IA d’Alfred (comme ci-dessus) ;
4. le modèle local, s’il est installé ;
5. le service par défaut du module (`ai[].default` de `module.json`), avec la même attente du clic qu’au 2 ;
6. sinon, l’erreur « à configurer » : `AppError` avec `detail.code = "ai-setup"`, `detail.module`,
   `detail.capability`. L’interface en fait une invitation à la configuration du module. Jamais un échec silencieux.

`via` dit quel niveau a servi : `module`, `recommended`, `capability`, `default`, `service`, `local`, `publisher` ou
`none`.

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
3. `ai_local.rs` la décrit sous la forme commune (`options`, `current`, `wanted`, `downloading`, `error`) et branche
   `ai.useLocalModel`, `ai.downloadLocalModel` et `ai.removeLocalModel` sur ses commandes. La rubrique et
   `AiNeedStep.tsx` la proposent alors sans autre code.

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
      "recommended": { "mode": "remote", "baseUrl": "https://api.groq.com/openai/v1", "model": "whisper-large-v3", "auth": "none" },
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

La configuration du module (`modules.setup`, `aiSteps`) montre une étape par capacité qui ne tourne pas, ou qui suit
la recommandation du module. Elle propose : télécharger le modèle local, ou « Configurer… » (la même modale que la
rubrique). Quand le service IA d’Alfred couvre la capacité, l’étape n’apparaît pas : il n’y a rien à demander. Le
choix est rangé par module (`ai.module.<module>.<capacité>`, clé au trousseau `ai-module-<module>-<capacité>`) et se
change ensuite sur la page du module, dans Réglages › Modules.

### Modules : recommander un modèle

`recommended` dit le modèle que l’éditeur conseille. Il passe avant le réglage de la fonctionnalité, mais
l’utilisateur garde la main : il force, pour ce module, « Comme le réglage de la fonctionnalité », le local ou une
autre API.

- `{ "mode": "remote", "baseUrl", "model", "auth": "none" | "publisher-key", "key"? }` : une API. Sans clé
  (`auth: "none"`), Alfred prend la clé que l’utilisateur a déjà saisie pour cet hôte (`ai-host-<hôte>`), sinon
  appelle sans clé. `publisher-key` : même avertissement que pour `default` (la clé est lisible par tous).
- `{ "mode": "local", "model"? }` : le modèle de cet ordinateur. Il ne sert que s’il est installé.

Une recommandation inutilisable (sans adresse, sans modèle, local absent) passe au niveau suivant. À l’installation,
`AiNeedStep` le dit : « Ce module utilise <modèle> chez <hôte>, recommandé par son éditeur : vos données y sont
envoyées. » `check` signale une recommandation mal formée comme une erreur (mode inconnu, adresse ou modèle absent
en `remote`, `publisher-key` sans clé), et la clé de l’éditeur comme un avertissement.

## Modèles secrets

Dans l’entreprise, certains modèles sont **publics** (les données partent chez un tiers) et d’autres **secrets** (sur
cet ordinateur, ou chez un service de confiance). Le code est dans `src-tauri/src/ai/ai_secret.rs`.

- **Estampille** : Réglages › Modèles › Répondre. Un agent (harnais et modèle, ou tous ses
  modèles) ou une API (hôte et modèle, ou tous ses modèles). Réglage `ai.secret.models` =
  `{ remote: [{ host, model }], harness: [{ provider, model }] }`, `model: "*"` pour tous. Tout le reste est public.
  Le modèle local est toujours secret. Un harnais lancé sur son modèle par défaut n’est secret que si tous ses modèles
  le sont : le CLI peut changer ce défaut. Le service IA d’Alfred se déclare secret au déploiement (`"secret": true`
  dans `ai-service.json`, ou `ALFRED_AI_SERVICE_SECRET=1`).
- **Module secret** : `"confidentiality": "secret"` dans `module.json`, qui voyage avec le module partagé.
  L’utilisateur peut aussi rendre secret un module chez lui (`ai.secret.module.<module>`, page du module), jamais retirer le secret qu’un module déclare.
- **Modèle par module** : la page du module règle le harnais, le modèle et
  l’effort de ses pages agent et de ses appels (`ai.oneShot`, `ai.startAgent`), préférence `agents.module.<module>`,
  en place de « Pages et fonctions ». Ordre d’une page agent : le choix pour la page, puis celui du module, puis
  celui prévu par la page, puis « Pages et fonctions ». Pour un module secret, les modèles publics sont inactifs dans
  le menu.

**La règle est tenue par le cœur**, jamais par l’interface seule :

1. capacités : `decide_for_module` écarte à chaque niveau un fournisseur public, comme s’il n’était pas réglé ; rien
   de secret : `AppError` avec `detail.code = "ai-secret"` (`via: "secret"` dans les étapes) ;
2. agents : `agents.start` vérifie le harnais et le modèle pour le module de l’appel unique (`module`, passé par la
   coquille) et pour le périmètre de la conversation (son module et les modules des fonctions accordées) ;
3. outils des agents : un agent dont la session ne tourne pas sur un modèle secret (ou sans session vivante)
   n’appelle aucune fonction d’un module secret (`alfred call`, Code Mode), ne lit ni ses états ni sa base
   (`db_query`), ne le voit pas dans `alfred api`, et le journal et les journaux des pages qu’il lit en sont filtrés ;
4. recherche par le sens : les lignes d’un module secret restent en attente tant que les vecteurs passent par une API
   publique, et sa recherche est refusée (le texte cherché partirait).

### Travail confié au modèle du module

Une conversation ne change jamais de modèle. Un module non secret s’atteint depuis n’importe quel modèle, même s’il a le
sien (AP-101). Quand elle doit toucher un module **secret** qui a son propre modèle, elle confie le travail à un **délégué
de ce module** (`src-tauri/src/agents/delegation.rs`, `ai_secret::guard_module`).

- **Modèle propre d’un module** (`module_agent::module_harness`) : celui qu’impose `agent` de `module.json` (la
  session de ses conversations le prend de toute façon), sinon la préférence `agents.module.<module>`.
- **Déclenchement** : une fonction (`alfred call`, `agentCode.call`), un état (`agentCode.state`) ou la base
  (`db_query`) d’un module secret, appelés depuis une session sur un modèle public, ne s’exécutent pas. Si le modèle
  réglé du module est secret, l’agent reçoit `detail.code = "module-model"` : « Ce module est secret et a son propre
  modèle (OpenCode · qwen3) : confie ce travail par `delegate` avec `module: "<module>"` et un objectif complet. »
  Sinon, `ai-secret`. Une
  conversation tenue à ce module (son délégué, ses pages) passe : sa session s’ouvre sur le modèle du module.
- **Délégation par module** : une tâche de `delegate` avec `module` prend le harnais, le modèle et l’effort du module,
  avant ce que la tâche ou la coordinatrice précisent ; son délégué reçoit le périmètre du module (`AgentScope`, `only:
  false`) et n’atteint que lui. Module secret sans modèle réglé, ou réglé sur un modèle public : la tâche est refusée
  avant tout lancement (`ai-secret`). Module absent : erreur. Une coordinatrice de page ne confie que son module.
- **Visible** : dans les « Tâches en arrière-plan » de la conversation, la tâche s’appelle « Tâche confiée à
  OpenCode · qwen3 (module Notes) · clé », avec « secret » quand le module l’est (`entrusted` de la conversation du
  délégué, `panel/TasksSection.tsx`).
- **Résultat d’un module secret** : si la coordinatrice ne tourne pas sur un modèle secret, elle ne reçoit que le
  statut et « Résultat gardé dans la conversation du délégué : le module <Nom> est secret. » : ni résumé, ni
  livrables, ni questions, dans le rapport comme dans `task_status` ; `read_report` lui est refusé (`ai-secret`).
  L’utilisateur lit le résultat dans la conversation du délégué.

Non couvert : un agent qui a le dossier de l’espace pour cwd lit les fichiers avec les outils de son harnais, hors
d’Alfred (la base `.alfred-local/data.sqlite` comprise). Les pages agent n’ouvrent que leur dossier de travail ;
l’agent de l’utilisateur, lui, ouvre l’espace.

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

- Clés au trousseau : `ai-provider-default` (l’API par défaut), `ai-provider-<capacité>` (l’API d’une
  fonctionnalité), `ai-module-<module>-<capacité>` (l’API d’un module), `ai-service-key` (service d’Alfred). Une clé
  saisie est aussi gardée pour son hôte (`ai-host-<hôte>`) : la même clé sert à toutes les fonctionnalités et
  recommandations qui visent cet hôte, sans la ressaisir. Effacer une clé efface aussi celle de l’hôte si c’est la
  même. Jamais renvoyées à l’interface (seulement `hasKey`), jamais dans un
  journal ni un message d’erreur : un message du service qui la citerait en est nettoyé.
- Une clé ne part qu’à l’hôte de son adresse : les redirections ne sont pas suivies.
- En distant, les données (texte, audio, images) quittent l’ordinateur pour ce service. En local, rien ne part.

## Agents : les capacités sans module

Les capacités servent aussi aux agents, sans module (AP-14, [agents-et-pastille.md](agents-et-pastille.md)). Le
catalogue des fonctionnalités (`src/features/modules/page/creation/features.json`) dit, pour chacune, les outils
d’agent qui la portent (`agent`) ou pourquoi elle ne sert pas aux agents (`agentExcluded`). Les outils sont dans
`src-tauri/src/agents/agent_capabilities.rs` ; chacun appelle la commande du cœur que le SDK appelle déjà, avec la même
résolution de la capacité :

| Capacité | Outils d’agent | Service du cœur |
| --- | --- | --- |
| Transcription, séparation des voix | `meeting_start`, `meeting_stop`, `meetings`, `meeting_read`, `transcribe_audio` | `meetings.record.start`, `meetings.record.stop`, `meetings.list`, `meetings.get`, `meetings.transcript`, `meetings.import` |
| Transcription d’un fichier, sans réunion | `transcribe_audio` (`textOnly: true`) | `voice.transcribe` (`voice/files.rs`), toujours en local |
| OCR, compréhension des images | `read_document` (`ocr: true`), `look_at_image` | `documents::extract_text`, `documents::ocr_file`, `vision.describe`, `vision.ask` |
| Pages d’un document en images | `document_pages` | `document_pages::pages` (rendu hayro de l’OCR, `pdf_render::render_page_at`) |
| Vecteurs | `semantic_search` | `module_semantic::search` |
| Voix | `<say>`, `<say aloud>` dans la réponse, sans outil | `voice::reply` |

Hors module, la capacité se résout sans module : `ocr::reader_any` (service choisi pour l’OCR, sinon modèle local) et
`vision::describer_any` (moteur réglé pour Alfred). Un agent à fiche n’a que les capacités cochées sur sa fiche ; le
guide de l’agent est `alfred guide capacites` (`docs/espace/marches/capacites.md`).

Les fiches se gèrent avec les mêmes outils pour Claude Code, Codex et OpenCode : `propose_agent` (créer, modifier),
`widen_agent --undo` (annuler), `remove_agent` et `restore_agent` (AP-165, `docs/agents-et-pastille.md`).

`app` (AP-172) donne aux agents les réglages des modèles (`ai.*`, `vision.*`, `ocr.*`), sauf les modèles secrets.

Les commandes de l’ordinateur (son, minuteurs, musique, écran, agenda) ne sont pas une capacité d’IA : outil `desk`
(AP-175, `docs/agents-et-pastille.md`).

## Commandes

| Commande | Rôle |
| --- | --- |
| `ai.providers` | `{ providers, service, default }` : pour chaque capacité, mode (`default`, `local`, `remote`, `managed`), API, `hasKey`, `sharedKey`, `defaultModel`, ce qui sert (`effective`, `via`, `effectiveHost`, `effectiveModel`), modèle local ; le réglage par défaut. |
| `ai.setProvider` | Réglage d’une fonctionnalité, ou par défaut avec `capability: "default"` : `{ capability, mode: "default" \| "local" \| "remote" \| "managed", remote: { baseUrl, model, voice }, defaultModel, key }`. `key` absente : inchangée ; vide : effacée. |
| `ai.moduleProviders` | En une commande, pour chaque module qui déclare `ai` (et la mémoire, `_memoire`) : ses étapes (`via`, `recommended` et `publisher` avec `waiting`, `general`) et ses avertissements. |
| `ai.setModuleProvider` | Choix pour un module : `{ module, capability, mode: "auto" \| "capability" \| "local" \| "remote" \| "publisher", remote, key }`. Rend ses étapes. |
| `ai.testProvider` | Essai : `GET /models`, sinon un petit appel de la capacité. Valeurs de l’écran essayées avant l’enregistrement. |
| `ai.listModels` | Les modèles d’une API (`GET {adresse}/models`), triés pour la capacité : `{ ok, models, filtered }`, ou `{ ok: false, reason: "unlisted" \| "failed", message }`. `unlisted` : saisie libre du modèle. |
| `ai.secret.list`, `ai.secret.setModel`, `ai.secret.setModule` | Modèles secrets : la liste (modèles estampillés, modules et leur secret, service d’Alfred) ; estampiller ou retirer un modèle (`{ kind: "harness", provider, model, secret }` ou `{ kind: "remote", baseUrl \| host, model, secret }`, `model` vide ou `*` : tous) ; rendre secret un module (`{ module, secret }`, refusé pour retirer un secret déclaré). |
| `ai.localModels` | Le modèle local de chaque capacité, sous une seule forme : `options` (taille, téléchargé, conseillé), `current`, `wanted`, `downloading`, `error`, `removable`. |
| `ai.useLocalModel`, `ai.downloadLocalModel`, `ai.removeLocalModel` | Choisir le modèle local d’une capacité (`{ capability, model, path? }`), le télécharger, le supprimer. Un modèle choisi absent reste `wanted` jusqu’à la fin du téléchargement. |

## Tests

`cargo test --lib ai_providers` : faux serveurs HTTP locaux (réponse, 401 sans fuite de clé, serveur qui ne répond
jamais, port fermé), formats (vecteurs, transcription, locuteurs, voix PCM et WAV, image en data URI), résolution
(module, recommandation, fonctionnalité, défaut, service d’Alfred, éditeur, rien d’utilisable), clé par hôte, liste
des modèles, reprise des places (`upgrade/tests.rs` : chaque combinaison, deux démarrages, coupure au milieu, service
ajouté après, module nouveau, espace injoignable). `cargo test --lib ai_local` : une forme par capacité. Côté interface : `SensesTab.test.tsx`, `moduleFeatures.test.tsx` et
`AiNeedStep.test.tsx` (le cœur qui ne répond jamais n’empêche pas l’affichage).

Non vérifié par les tests : un vrai service (OpenAI, vLLM, le service de l’entreprise), et Windows.
