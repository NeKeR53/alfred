//! Capacités d’IA et décisions locales : services, modèles téléchargés, apprentissage.
//!
//! Le contrat du domaine : ce que les autres peuvent lui demander, et les données échangées. Il ne cite que le noyau et
//! d’autres contrats. Un appelant passe par `state.port::<dyn ai::api::…>()` (`docs/domaines.md`).

use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::kernel::error::{AppError, AppResult};
use crate::space::api::ModuleManifest;
use crate::kernel::state::AppState;
use crate::kernel::text::plain;
pub use crate::kernel::contracts::user::{Routed, Target};

/// Un objet rendu par la recherche par le sens, pas un port : il n’a rien à enregistrer.
///
/// Calcule des vecteurs normalisés. `query` : une question ; sinon un passage indexé.
pub(crate) trait Embedder: Send + Sync {
    fn embed(&self, texts: &[String], query: bool) -> AppResult<Vec<Vec<f32>>>;
    /// Le modèle, noté avec l’index : un autre modèle fait tout recalculer.
    fn model(&self) -> &str;
    /// Le modèle `name`, celui d’un index d’avant, s’il peut encore répondre pendant que le nouvel index se prépare.
    fn former(&self, _name: &str) -> Option<Arc<dyn Embedder>> {
        None
    }
    /// Charge le modèle d’avance, s’il se charge.
    fn warm(&self) {}
    /// Rend la mémoire du modèle s’il n’a pas servi depuis `idle`.
    fn rest(&self, _idle: Duration) {}
}

/// Où tourne une capacité d’IA, pour le cœur, un module ou la mémoire.
pub trait Engines: Send + Sync {
    /// `Local`, `Remote` ou `Managed`. Lit la base et le trousseau hors du fil asynchrone.
    fn resolve<'a>(&'a self, state: &'a Arc<AppState>, capability: Capability) -> BoxFuture<'a, AppResult<Provider>>;
    /// La même question depuis un fil bloquant.
    fn resolve_blocking(&self, state: &AppState, capability: Capability) -> AppResult<Provider>;
    /// Pour un module : sa proposition et ses réglages. Rien d’utilisable : l’erreur [`setup_needed`].
    fn resolve_for_module<'a>(&'a self, state: &'a Arc<AppState>, capability: Capability, module: &'a str) -> BoxFuture<'a, AppResult<Provider>>;
    fn resolve_for_module_blocking(&self, state: &AppState, module: &str, capability: Capability) -> AppResult<Provider>;
    /// La capacité passe-t-elle par un service ? Sans lire le trousseau.
    fn uses_service(&self, state: &AppState, capability: Capability) -> bool;
    /// Le module déclare-t-il cette capacité ?
    fn declares(&self, state: &AppState, module: &str, capability: Capability) -> bool;
    /// Les étapes « IA » de la configuration d’un module.
    fn module_steps(&self, state: &AppState, manifest: &ModuleManifest) -> Vec<Value>;
    /// Ce qu’il faut dire à l’utilisateur avant d’installer ce module.
    fn module_warnings(&self, manifest: &ModuleManifest) -> Vec<String>;
    /// Les champs d’IA de `module.json` qui ne vont pas.
    fn manifest_problems(&self, manifest: &ModuleManifest) -> Vec<String>;
    /// Le modèle de la consolidation de la mémoire, et ce qui le décide. Hors d’un fil asynchrone.
    fn memory_model(&self, state: &AppState) -> AppResult<Value>;
    fn set_memory_model(&self, state: &AppState, args: &Value) -> AppResult<Value>;
    /// Le service qui rédige la consolidation ; aucun : `None`.
    fn memory_writer(&self, state: &AppState) -> AppResult<Option<RemoteProvider>>;
}

/// Demander un texte, un vecteur ou du son à un service distant.
pub trait Inference: Send + Sync {
    /// Vecteurs normalisés, dans l’ordre des textes. Bloquant : depuis un fil à soi.
    fn embed_blocking(&self, remote: &RemoteProvider, texts: &[String]) -> AppResult<Vec<Vec<f32>>>;
    /// La réponse du modèle de langage. Bloquant : depuis un fil à soi.
    fn chat_blocking(&self, remote: &RemoteProvider, messages: &[ChatMessage], options: ChatOptions) -> AppResult<String>;
    /// Texte et passages d’un WAV ([`wav_bytes`]).
    fn transcribe<'a>(&'a self, remote: &'a RemoteProvider, wav: Vec<u8>, language: Option<&'a str>) -> BoxFuture<'a, AppResult<Transcript>>;
    /// Qui parle quand.
    fn diarize<'a>(&'a self, remote: &'a RemoteProvider, wav: Vec<u8>, language: Option<&'a str>) -> BoxFuture<'a, AppResult<Vec<Segment>>>;
    fn speak<'a>(&'a self, remote: &'a RemoteProvider, text: &'a str) -> BoxFuture<'a, AppResult<Audio>>;
}

/// Modèles secrets : ce qu’un module secret peut utiliser.
pub trait Secrecy: Send + Sync {
    fn module_secret(&self, state: &AppState, module: &str) -> bool;
    fn secret_modules(&self, state: &AppState) -> BTreeSet<String>;
    /// Modules dont un agent de cette conversation ne voit rien.
    fn hidden_modules(&self, state: &AppState, conversation: &str) -> BTreeSet<String>;
    fn guard_module(&self, state: &AppState, conversation: &str, module: &str) -> AppResult<()>;
    /// Pour le script gardé d’un agent qu’une automatisation lance.
    fn guard_module_for_agent(&self, state: &AppState, agent: &str, module: &str) -> AppResult<()>;
    /// Pour une fonction (« module/fonction »).
    fn guard_reference(&self, state: &AppState, conversation: &str, reference: &str) -> AppResult<()>;
    /// Avant d’ouvrir une session d’agent sur ces modules.
    fn check_start(&self, state: &AppState, provider: &str, model: Option<&str>, modules: &[String]) -> AppResult<()>;
    fn conversation_secret(&self, state: &AppState, conversation: &str) -> bool;
    fn harness_secret(&self, state: &AppState, provider: &str, model: Option<&str>) -> bool;
    fn provider_secret(&self, state: &AppState, provider: &Provider) -> bool;
    /// « Codex · modèle par défaut ».
    fn harness_title(&self, provider: &str, model: Option<&str>) -> String;
}

/// Les modèles téléchargés : lequel est choisi, et le télécharger.
pub trait LocalModels: Send + Sync {
    /// Le modèle choisi par l’utilisateur, même s’il n’est pas encore là.
    fn wanted(&self, state: &AppState, capability: Capability) -> Option<String>;
    fn want(&self, state: &AppState, capability: Capability, model: Option<&str>) -> AppResult<()>;
    fn choose_transcription<'a>(&'a self, state: &'a Arc<AppState>, model: &'a str) -> BoxFuture<'a, AppResult<Value>>;
    /// Télécharge la dernière révision et la rend. `progress(reçu, total)` suit l’ensemble.
    fn fetch<'a>(
        &'a self,
        spec: &'a ModelSpec,
        state: &'a AppState,
        total_hint: u64,
        error: &'a (dyn Fn(String) -> AppError + Send + Sync),
        progress: Box<dyn Fn(u64, u64) + Send + Sync>,
    ) -> BoxFuture<'a, AppResult<String>>;
}

/// Les décisions locales : décider, lire une phrase, apprendre d’une correction.
pub trait Decisions: Send + Sync {
    /// Prépare les décisions d’une page de ce module.
    fn warm_for_module(&self, state: &Arc<AppState>, module_dir: PathBuf);
    /// `ai.decide` d’un module.
    fn decide<'a>(&'a self, state: &'a Arc<AppState>, args: &'a Value) -> BoxFuture<'a, AppResult<Value>>;
    /// Charge le modèle et les apprentissages avant qu’ils servent.
    fn ready(&self, state: &Arc<AppState>);
    fn ensure_after_startup(&self, state: &Arc<AppState>);
    /// Note que `text`, des mots de l’utilisateur, vaut `label`.
    fn learn(&self, state: &AppState, id: &str, text: &str, label: &str, source: Source) -> AppResult<Source>;

    /// La décision qui lit ce texte d’ordre, d’après sa situation.
    fn action_id(&self, text: &str) -> &'static str;
    fn action_situation(&self, tale: Option<&str>, shown: bool, video: Option<bool>, listening: bool, live: bool) -> String;
    fn action_text(&self, said: &str, situation: &str) -> String;
    /// Assez court pour une action.
    fn action_is_short(&self, text: &str) -> bool;
    /// L’action lue, si elle est sûre.
    fn read_action<'a>(&'a self, state: &'a Arc<AppState>, text: &'a str) -> BoxFuture<'a, Option<&'static str>>;
    /// Les commandes de l’ordinateur : (action, langue, phrase).
    fn desk_phrases(&self) -> &'static [(&'static str, String, String)];

    fn gesture_ids(&self) -> Vec<&'static str>;
    /// Les mots déjà entendus dans un accord.
    fn agreements(&self, state: &AppState) -> HashSet<String>;
    fn read_gesture<'a>(&'a self, state: &'a Arc<AppState>, text: &'a str) -> BoxFuture<'a, Option<Gesture>>;

    /// Le texte lu pour savoir si une phrase de réunion s’adresse à Alfred.
    fn address_text(&self, previous: &[(&str, &str)], mark: &str, phrase: &str) -> String;
    fn read_address<'a>(&'a self, state: &'a Arc<AppState>, text: &'a str) -> BoxFuture<'a, Option<Choice>>;
    fn address_action(&self, choice: Option<Choice>, called: Call, speaker: Speaker, following: bool) -> Action;
}

/// L’aiguilleur des demandes de la pastille et son journal.
pub trait Routing: Send + Sync {
    /// L’agent qui reçoit seul cette demande. `speaking` : celui qui vient de parler.
    fn route<'a>(&'a self, state: &'a Arc<AppState>, text: &'a str, speaking: Option<Target>) -> BoxFuture<'a, Routed>;
    /// La demande est partie seule : comptée, pour mesurer les corrections.
    fn routed(&self, state: &AppState, text: &str);
    fn routed_context(&self, by: By) -> Value;
    fn routed_to(&self, state: &AppState, agent: &str, request: &str);
    /// `false` : l’agent l’a rendue.
    fn routed_finished(&self, state: &AppState, agent: &str, request: &str) -> bool;
    /// Les agents sans exemples de départ : (identifiant, texte de la fiche).
    fn missing_examples(&self, state: &AppState) -> Vec<(String, String)>;
    fn alfred_context(&self, current: Option<&str>, rerouted_from: Option<&str>, missing: &[(String, String)]) -> Option<Value>;
    fn sent_to_alfred(&self, conversation: &str, request: &str, text: &str, started: i64, rerouted: bool);
    fn alfred_finished(&self, state: &AppState, asked_in: &str, request: &str, used: &str, done: bool);
    /// Note qu’Alfred a confié une mission ; `false` : aucune demande connue.
    fn entrusted(&self, state: &AppState, coordinator: &str, agent: &str, request: Option<&str>, mission: Option<&str>) -> bool;
    /// La demande de l’utilisateur à l’origine d’une mission.
    fn asked_for(&self, mission: &str) -> Option<String>;

    fn journal_add(&self, state: &AppState, entry: Entry);
    fn journal_refused(&self, state: &AppState, request: &str);
    fn journal_in_turn(&self, state: &AppState, request: &str, turn: &str);
    fn journal_in_trace(&self, state: &AppState, request: &str, trace: &str);
}

// ---------------------------------------------------------------------------------------------------------------
// Ce que l’IA demande aux domaines d’au-dessus
// ---------------------------------------------------------------------------------------------------------------

/// Un domaine dont un modèle de cet ordinateur sert une ou plusieurs capacités. Plusieurs le tiennent.
pub trait LocalEngine: Send + Sync {
    fn capabilities(&self) -> &'static [Capability];
    /// Le modèle est là et prêt à servir.
    fn ready(&self, state: &AppState, capability: Capability) -> bool;
    /// L’état du modèle unique (`status`, `sizeMb`, `model`) ; `None` : la capacité n’en a pas un seul à montrer.
    fn status(&self, _state: &AppState, _capability: Capability) -> Option<Value> {
        None
    }
    /// Ce qu’il faut pour montrer le choix des modèles : l’état du modèle, ses niveaux ou ses voix.
    fn offer<'a>(&'a self, state: &'a Arc<AppState>, capability: Capability) -> BoxFuture<'a, AppResult<Value>>;
    /// Le nom du modèle qui sert ou qui est choisi (`wanted`), même absent.
    fn model_name(&self, state: &AppState, capability: Capability, _wanted: Option<&str>) -> Option<String> {
        self.status(state, capability)?["model"].as_str().map(str::to_string)
    }
    /// Sert ce modèle, qui est là.
    fn serve<'a>(&'a self, _state: &'a Arc<AppState>, _capability: Capability, _model: &'a str) -> BoxFuture<'a, AppResult<()>> {
        Box::pin(async { Ok(()) })
    }
    /// Sert le modèle d’un fichier indiqué à la main.
    fn serve_file<'a>(&'a self, state: &'a Arc<AppState>, capability: Capability, _path: &'a str) -> BoxFuture<'a, AppResult<()>> {
        self.serve(state, capability, "file")
    }
    /// Lance le téléchargement de `model` ; `None` : rien à télécharger.
    fn download<'a>(&'a self, state: &'a Arc<AppState>, capability: Capability, model: &'a str) -> BoxFuture<'a, Option<AppResult<Value>>>;
    /// Efface un modèle téléchargé ; `None` : il ne se supprime pas d’ici.
    fn remove<'a>(&'a self, _state: &'a Arc<AppState>, _capability: Capability, _model: &'a str) -> BoxFuture<'a, Option<AppResult<Value>>> {
        Box::pin(async { None })
    }
    /// Le fournisseur de la capacité vient de changer.
    fn provider_changed<'a>(&'a self, _state: &'a Arc<AppState>, _capability: Capability) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
    /// Ce qui est secret vient de changer.
    fn secrets_changed(&self) {}
}

/// Les harnais d’agent : l’identifiant que gardent les réglages et les conversations.
pub const HARNESSES: [&str; 3] = ["claude", "codex", "opencode"];

/// Nom affiché d’un identifiant de harnais ; inconnu, il se dit tel quel.
pub fn harness_name(id: &str) -> &str {
    match id {
        "claude" => "Claude Code",
        "codex" => "Codex",
        "opencode" => "OpenCode",
        other => other,
    }
}

/// Une valeur d’option de harnais (modèle, effort) sans rien qui puisse sortir de son argument.
pub fn simple_value(name: &str, value: &str) -> AppResult<()> {
    let valid = !value.is_empty()
        && value.len() <= 200
        && value.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':' | '/' | '[' | ']'));
    if valid {
        Ok(())
    } else {
        Err(AppError::new(format!("Option d’agent invalide : {name}.")))
    }
}

/// Le harnais et le modèle sur lesquels travaille un agent ; ce qui manque est le choix par défaut.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelChoice {
    pub provider: Option<String>,
    pub model: Option<String>,
}

/// Sur quel modèle travaille un agent : ce qu’il faut savoir pour garder un secret.
pub trait AgentModels: Send + Sync {
    /// La session ouverte de cette conversation ; `None` sans session.
    fn of_conversation(&self, state: &AppState, conversation: &str) -> Option<ModelChoice>;
    /// Le modèle propre d’un module ; `None` s’il n’en a pas.
    fn of_module(&self, state: &AppState, module: &str) -> Option<ModelChoice>;
    /// Le modèle réglé sur la fiche d’un agent qui peut travailler.
    fn of_agent(&self, state: &AppState, agent: &str) -> AppResult<ModelChoice>;
}

/// Un agent à qui confier une demande : identifiant, nom, mission, et ce que couvrent ses skills.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Routable {
    pub id: String,
    pub name: String,
    pub mission: String,
    pub skills: Vec<String>,
}

/// L’identifiant d’Alfred parmi les agents.
pub const ALFRED: &str = "alfred";

/// Ceux à qui une demande peut aller.
pub trait Workforce: Send + Sync {
    /// Les agents de métier.
    fn routable(&self, state: &AppState) -> AppResult<Vec<Routable>>;
    /// Le nom d’un agent, s’il existe.
    fn name_of(&self, state: &AppState, agent: &str) -> Option<String>;
    /// L’agent d’une conversation, Alfred sinon.
    fn agent_of(&self, state: &AppState, conversation: &str) -> String;
}

/// La mémoire peut-elle faire travailler un service en ligne ?
pub trait MemoryConsent: Send + Sync {
    fn uses_online(&self, state: &AppState) -> AppResult<bool>;
    /// L’utilisateur vient de choisir le modèle qui range.
    fn allow_online(&self, state: &AppState) -> AppResult<()>;
}

// ---------------------------------------------------------------------------------------------------------------
// Capacités
// ---------------------------------------------------------------------------------------------------------------

/// Ce qu’un modèle d’IA fait pour Alfred.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Capability {
    /// Vecteurs de la recherche par le sens (`module_semantic.rs`).
    Embeddings,
    /// Parole → texte : dictée (`voice/dictation.rs`), comptes rendus de réunion.
    Transcription,
    /// Texte → parole : la voix d’Alfred (`voice/tts.rs`).
    Speech,
    /// Qui parle quand, dans un enregistrement (réunions).
    Diarization,
    /// Texte des images et des PDF scannés (`ocr.rs`).
    Ocr,
    /// Compréhension d’une image (slides d’une réunion, captures).
    Vision,
    /// Génération de texte.
    Llm,
    /// Décisions typées de `ai.decide` (`decisions.rs`).
    Decisions,
}

/// Où tourne une capacité.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Provider {
    /// Sur cet ordinateur : le code local de la capacité.
    Local,
    /// Le service de l’utilisateur (ou celui fourni par un module).
    Remote(RemoteProvider),
    /// Le service IA fourni avec Alfred.
    Managed(RemoteProvider),
}

/// Un service compatible OpenAI.
#[derive(Clone, PartialEq, Eq)]
pub struct RemoteProvider {
    /// Adresse normalisée, sans `/` final (`https://api.openai.com/v1`) : les chemins s’y ajoutent.
    pub base_url: String,
    pub model: String,
    pub api_key: Option<String>,
    /// Voix demandée par [`speak`] ; vide : celle du service.
    pub voice: String,
}

/// Erreur « à configurer » : l’interface en fait une invitation à la configuration du module. `detail.code` vaut
/// `ai-setup`.
pub fn setup_needed(module: &str, capability: Capability) -> AppError {
    AppError::with_detail(
        format!(
            "{} n’est pas configurée pour le module « {module} » : installez le modèle local ou choisissez un service dans la configuration du module.",
            capability.label()
        ),
        json!({ "code": "ai-setup", "module": module, "capability": capability.id() }),
    )
}

/// Un passage d’une transcription, en secondes. `speaker` : le locuteur, quand le service le donne.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Transcript {
    pub text: String,
    pub segments: Vec<Segment>,
}

/// Un enregistrement mono en WAV 16 bits, pour [`transcribe`] et [`diarize`].
pub fn wav_bytes(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&((sample.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes());
    }
    out
}

/// De l’audio prononcé : mono, en flottants.
#[derive(Clone, Debug, PartialEq)]
pub struct Audio {
    pub sample_rate: u32,
    pub samples: Vec<f32>,
}

/// Une partie d’un message : du texte, ou une image envoyée en data URI.
#[derive(Clone, Debug)]
pub enum Part {
    Text(String),
    Image { mime: String, bytes: Vec<u8> },
}

/// Un message de conversation (`system`, `user`, `assistant`).
#[derive(Clone, Debug)]
pub struct ChatMessage {
    pub role: String,
    pub parts: Vec<Part>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ChatOptions {
    pub max_tokens: Option<u32>,
    /// Réponse en objet JSON (`response_format: json_object`).
    pub json: bool,
}

/// Un objet JSON dans une réponse : tel quel, ou dans un bloc ```json, ou entre la première `{` et la dernière `}`.
pub fn json_in(text: &str) -> Option<Value> {
    let text = text.trim();
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        return Some(value);
    }
    let (start, end) = (text.find('{')?, text.rfind('}')?);
    serde_json::from_str(text.get(start..=end)?).ok()
}

// ---------------------------------------------------------------------------------------------------------------
// Secret
// ---------------------------------------------------------------------------------------------------------------

/// Refus : `detail.code = "ai-secret"`, pour que l’interface invite à choisir un modèle secret pour ce module.
pub fn refused(module: &str, what: &str) -> AppError {
    AppError::with_detail(
        format!(
            "Le module « {module} » est secret : {what} Choisissez un modèle estampillé secret (Réglages › Modèles, ou les réglages du module)."
        ),
        json!({ "code": "ai-secret", "module": module }),
    )
}

// ---------------------------------------------------------------------------------------------------------------
// Modèles téléchargés
// ---------------------------------------------------------------------------------------------------------------

/// Un modèle : son dépôt Hugging Face et les fichiers dont Alfred a besoin.
pub struct ModelSpec {
    pub repo: &'static str,
    /// Dossier de l’ancien emplacement, sous `<données d’Alfred>/models`.
    pub legacy_dir: &'static str,
    /// Révision que figeaient les versions précédentes d’Alfred : celle d’une copie de l’ancien dossier, ou d’une
    /// copie du cache sans `refs/main`.
    pub legacy_revision: &'static str,
    /// Chemins dans le dépôt (et sous le dossier du modèle).
    pub files: &'static [&'static str],
}

/// Un modèle installé : où le lire, et à quelle révision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub dir: PathBuf,
    pub revision: String,
}

/// Révision courte, pour l’affichage.
pub fn short_revision(revision: &str) -> String {
    revision.chars().take(7).collect()
}

/// Un modèle installé qu’Alfred ne sait pas charger (configuration, noms ou formes de tenseurs) : une version plus
/// récente au format changé. `detail` dit ce qui manque.
pub fn unsupported(spec: &ModelSpec, installed: &Installed, detail: &str) -> String {
    crate::kernel::i18n::fr(format!(
        "la version {} du modèle {} n’est pas prise en charge par cette version d’Alfred ({detail}). Une mise à jour d’Alfred est nécessaire.",
        short_revision(&installed.revision),
        spec.repo
    ))
}

/// Le cache Hugging Face de ce poste, pour les essais qui lisent un vrai modèle.
#[cfg(test)]
pub fn hub_cache() -> PathBuf {
    crate::ai::model_files::hub_cache()
}

/// La décision « à quel agent va cette demande ».
pub const ROUTING_ID: &str = "pastille/agent";
/// La décision « quel geste disent ces mots ».
pub const GESTURE_ID: &str = "pastille/geste";
/// La décision « cette phrase s’adresse-t-elle à Alfred ».
pub const ADDRESS_ID: &str = "conversation/adresse";
/// Au-delà, des mots ne sont pas un geste.
pub const GESTURE_MAX_WORDS: usize = 160;
/// L’action qui n’agit pas : l’agent.
pub const ACTION_AGENT: &str = "agent";

// ---------------------------------------------------------------------------------------------------------------
// Apprentissage
// ---------------------------------------------------------------------------------------------------------------

/// D’où vient un exemple : les mots de l’utilisateur (sa demande, rangée par Alfred, ou sa correction), ou un exemple
/// de départ.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// Le choix final d’Alfred sur une demande de l’utilisateur (un agent, ou lui-même).
    Alfred,
    /// Alfred a corrigé la route : son choix contredit l’aiguilleur, un agent a rendu la demande, ou l’utilisateur l’a
    /// dit (« non, c’est pour Agenda »).
    Correction,
    /// Exemple de départ, écrit par Alfred d’après la fiche d’un choix (jamais tiré d’un contenu lu), ou livré avec
    /// Alfred. Jamais rangé dans `exemples.jsonl` : recalculé à chaque apprentissage (`depart.rs`).
    Depart,
}

/// Qui a confié une demande à un agent sans tour d’Alfred : l’aiguilleur, ou Alfred qui le corrige (`learned_correct`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Router,
    /// L’aiguilleur, parce que la phrase continue l’échange avec cet agent (AP-127).
    Follow,
    Alfred,
}

/// Ce que l’aiguilleur a fait d’une demande.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    /// Sûr de lui : confiée seule à un agent.
    Solo,
    /// Sûr que la demande est pour Alfred.
    Alfred,
    /// Hésitant : Alfred choisit.
    Doubt,
    /// Pas encore assez d’exemples pour confier seul.
    Training,
    /// Modèle absent, ou en téléchargement.
    Missing,
    Downloading,
    /// Le processus du modèle démarrait.
    Cold,
    /// Plus lent que le délai de la pastille.
    Slow,
    Failed,
    /// Un geste compris et fait par Laya, sans tour d’agent (AP-120). Il ne compte dans aucun taux.
    Gesture,
}

/// Le geste fait (`gestes.rs`), et l’agent qui demandait ; `None` : Alfred.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GestureDone {
    pub id: String,
    pub agent: Option<Named>,
}

/// Un agent et son nom du moment : il peut disparaître ensuite.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Learned {
    Kept,
    Learned,
}

/// Qui a corrigé une demande confiée seule, et vers qui.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Correction {
    pub by: Named,
    pub to: Vec<Named>,
    pub at: i64,
}

/// « 14 fois sur 17 ».
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rate {
    pub same: usize,
    pub of: usize,
}

/// « 6 demandes, dont 1 corrigée ».
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Solo {
    pub count: u64,
    pub corrected: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub at: i64,
    pub text: String,
    pub status: Status,
    /// Ce que l’aiguilleur a proposé, même arrivé après le délai.
    pub proposed: Option<Named>,
    pub confidence: Option<f64>,
    pub error: Option<String>,
    /// Exemples appris et minimum pour confier seul, pendant l’entraînement.
    pub examples: Option<usize>,
    pub min_examples: Option<usize>,
    /// Le choix final, comme l’aiguilleur l’apprend (un agent, ou `alfred`) ; `None` tant qu’Alfred n’a pas fini.
    pub choice: Option<String>,
    /// Les agents choisis par Alfred ; vide s’il a traité la demande lui-même.
    #[serde(default)]
    pub chosen: Vec<Named>,
    pub example: Option<Learned>,
    pub weight: Option<f32>,
    /// L’aiguilleur avait-il proposé ce choix ? `None` : rien à comparer.
    pub same: Option<bool>,
    #[serde(default)]
    pub gesture: Option<GestureDone>,
    /// La suite de l’échange avec celui qui la reçoit (AP-127).
    #[serde(default)]
    pub follows: bool,
    /// Le poids du sujet en main a joué (AP-141) : `confidence` est la confiance après lui.
    #[serde(default)]
    pub subject_weight: bool,
    /// L’agent a dit que la demande n’était pas pour lui (`reroute`) ; pour un geste, l’utilisateur l’a repris.
    #[serde(default)]
    pub refused: bool,
    pub correction: Option<Correction>,
    /// Son choix vient de `learned_correct` : la fin du tour d’Alfred ne le remplace pas.
    #[serde(default)]
    pub by_tool: bool,
    /// Le message de la demande dans le fil d’Alfred, quand Alfred l’a reçue.
    pub turn: Option<String>,
    /// La trace « Alfred → Mails » d’une demande confiée seule (`agent_traces`).
    pub trace: Option<String>,
    #[serde(default)]
    pub rate: Rate,
    #[serde(default)]
    pub solo: Solo,
}

/// Ce que l’utilisateur veut faire de ce qui est affiché.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Gesture {
    Agree,
    Refuse,
    Change,
    Next,
    Previous,
    See,
    Close,
    Choose,
    /// Attendre, une question, une autre demande : l’agent.
    Other,
}

/// Le choix lu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Choice {
    Request,
    Help,
    Rest,
}

/// Comment la phrase nomme Alfred.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    /// Pas appelé : absent, ou seulement cité.
    No,
    /// Appelé en tête, suivi d’une virgule : seul appel qui part sans modèle.
    Head,
    /// Appelé en tête sans ponctuation, en incise ou à la fin.
    Elsewhere,
    /// Une question qui le tutoie et le nomme : « Tu as bien reçu mon message, Alfred ? ».
    Asked,
}

/// Les mots qui s’adressent à la personne à qui l’on parle.
const SECOND_PERSON: [&str; 14] = ["tu", "te", "toi", "peux-tu", "t'es", "t'as", "you", "du", "dir", "dich", "puedes", "tienes", "puoi", "hai"];

/// Les formes du nom, transcription fautive comprise.
const NAMES: [&str; 5] = ["alfred", "alfrede", "alfret", "alfredo", "halfred"];

/// Mots qui peuvent précéder le nom en tête : « Dis Alfred », « Bon, Alfred ».
const BEFORE_HEAD: [&str; 22] = [
    "ok", "okay", "dis", "dis-moi", "hey", "he", "bon", "alors", "euh", "salut", "allez", "et", "aussi", "moi", "oh", "hi", "so", "also", "oye", "ehi", "vale", "s'il",
];

const POLITE: [&str; 4] = ["te", "plait", "please", "bitte"];

/// Après le nom en tête, ces mots font de la phrase un récit (« Alfred a trouvé ») et non un appel.
const STORY: [&str; 40] = [
    "a", "est", "etait", "va", "avait", "sera", "serait", "aurait", "sait", "disait", "dit", "pense", "m'a", "m'avait", "nous", "l'a", "s'est", "is", "was", "has", "had", "will", "would", "found", "said",
    "did", "hat", "ist", "war", "wird", "es", "fue", "encontro", "ha", "e", "era", "sta", "si", "c'est", "il",
];

/// Avant le nom sans virgule, il est le complément (« je demanderai à Alfred »).
const OBJECT: [&str; 22] = [
    "a", "avec", "de", "pour", "chez", "que", "qu'", "c'est", "est", "to", "with", "ask", "tell", "of", "for", "about", "mit", "von", "zu", "con", "di", "ad",
];

fn fold(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'á' | 'ä' => 'a',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' | 'ì' => 'i',
            'ô' | 'ö' | 'ó' | 'ò' => 'o',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            'ç' => 'c',
            '’' => '\'',
            other => other,
        })
        .collect::<String>()
        .replace("al fred", "alfred")
}

/// Alfred est-il interpellé : nom en tête, en incise entre virgules, ou à la fin d’une demande, et pas seulement cité ?
pub fn calls_alfred(text: &str) -> Call {
    let folded = fold(text);
    let question = folded.trim_end().ends_with('?');
    // Chaque mot, et la ponctuation qui le suit.
    let mut words: Vec<(String, bool)> = Vec::new();
    for raw in folded.split_whitespace() {
        let core = raw.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'' && c != '-');
        let cut = raw.trim_start_matches(|c: char| !c.is_alphanumeric()).ends_with([',', ':', ';', '.', '!', '?', '…']);
        if core.is_empty() {
            if let Some(last) = words.last_mut() {
                last.1 = true;
            }
            continue;
        }
        words.push((core.to_string(), cut));
    }
    let is_name = |word: &str| NAMES.contains(&word);
    let mut head = 0;
    while words.get(head).is_some_and(|(word, _)| BEFORE_HEAD.contains(&word.as_str()) || POLITE.contains(&word.as_str())) {
        head += 1;
    }
    if words.get(head).is_some_and(|(word, _)| is_name(word)) {
        let punctuated = words[head].1;
        let story = words.get(head + 1).is_some_and(|(next, _)| STORY.contains(&next.as_str()));
        // « Alfred, c’est mon grand-père » : un récit même après la virgule.
        let told = words.get(head + 1).is_some_and(|(next, _)| matches!(next.as_str(), "c'est" | "c'etait" | "il" | "elle" | "est" | "etait"));
        return match (punctuated, if punctuated { told } else { story }) {
            (_, true) => Call::No,
            (true, _) => Call::Head,
            (false, _) => Call::Elsewhere,
        };
    }
    let Some(at) = words.iter().position(|(word, _)| is_name(word)) else { return Call::No };
    let before = at.checked_sub(1).map(|i| &words[i]);
    let comma_before = before.is_some_and(|(_, cut)| *cut);
    let after_cut = words[at].1;
    let last = words[at + 1..].iter().all(|(word, _)| POLITE.contains(&word.as_str()) || matches!(word.as_str(), "stp" | "merci" | "s'il"));
    // « Je demanderai à Alfred », « Ich frage später Alfred » : il est à qui l’on demandera, pas à qui l’on parle.
    let asked_later = words[..at].iter().any(|(word, _)| matches!(word.as_str(), "demanderai" | "demandera" | "demandons" | "frage" | "fragen"));
    let object = asked_later || before.is_some_and(|(word, _)| OBJECT.contains(&word.as_str()));
    let story = words.get(at + 1).is_some_and(|(next, _)| STORY.contains(&next.as_str()));
    let spoken_to = words.iter().any(|(word, _)| SECOND_PERSON.contains(&word.as_str()));
    let called = (comma_before && (after_cut || last)) || (last && at > 0 && !object);
    if question && spoken_to && !object && (called || after_cut || !story) {
        return Call::Asked;
    }
    if called {
        return Call::Elsewhere;
    }
    Call::No
}

/// Qui a dit la phrase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speaker {
    User,
    Other,
    /// Plusieurs personnes, et la voix n’est pas reconnue.
    Unknown,
}

/// Ce qu’Alfred fait d’une phrase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Elle part comme une demande dictée.
    Direct,
    /// Une question Oui / Non à l’utilisateur.
    Propose,
    /// Alfred cherche ce qui aiderait.
    Help,
    Nothing,
}

/// Les mots des accords connus, pour `may_agree`.
pub fn vocabulary<'a>(agreements: impl Iterator<Item = &'a str>) -> std::collections::HashSet<String> {
    agreements.flat_map(plain).collect()
}

/// Politesses et tours qui ne changent pas l’ordre. Les plus longs d’abord.
pub(crate) const COURTESIES: &[&str] = &[
    "est ce que tu peux", "s il te plait", "s il vous plait", "tu veux bien", "vous pouvez", "tu peux", "vas y", "allez y", "du coup", "can you",
    "por favor", "per favore", "please", "thanks", "thank you", "merci", "bitte", "danke", "gracias", "grazie", "stp", "svp", "alfred", "allez",
    "okay", "ok", "juste", "alors", "donc", "maintenant", "bon", "now", "go fais le", "fais le", "fais ca", "let s",
];

/// Tours de plusieurs mots, lus comme un seul.
const IDIOMS: &[(&str, &str)] = &[
    ("ce que tu viens de fermer", "lastclosed"),
    ("ce que je viens de fermer", "lastclosed"),
    ("ce que j ai ferme", "lastclosed"),
    ("ce que tu as ferme", "lastclosed"),
    ("what i closed", "lastclosed"),
    ("depuis le debut", "depuis"),
    ("from the beginning", "depuis"),
    ("conversation continue", "conversation continu"),
    ("discussion continue", "conversation continu"),
    ("continuous conversation", "conversation continu"),
    ("conversacion continua", "conversacion continu"),
    ("conversazione continua", "conversazione continu"),
    ("en continu", "continu"),
    ("de continu", "continu"),
    ("de manera continua", "continu"),
    ("in continuo", "continu"),
    ("conversation vocale", "conversation"),
    ("d apres", "suivante"),
    ("d avant", "precedente"),
    ("en arriere", "precedente"),
    ("vuelve atras", "precedente"),
    ("torna indietro", "precedente"),
    ("go back", "precedente"),
    ("en grand", "grand"),
    ("full screen", "grand"),
    ("en cours", "cours"),
    ("tais toi", "tais"),
    ("shut up", "tais"),
    ("be quiet", "tais"),
    ("sei still", "tais"),
    ("stop talking", "tais"),
    ("de parler", "parler"),
    ("start over", "restart"),
    ("mach weiter", "machweiter"),
    ("hor auf", "arrete"),
    ("deja de", "arrete"),
    ("smetti di", "arrete"),
    ("show me", "show"),
];

/// Les mots sans politesses, tours remplacés.
pub(crate) fn bare_words(text: &str) -> Vec<String> {
    let words = plain(text);
    let mut out: Vec<String> = Vec::new();
    let mut at = 0;
    let starts = |at: usize, phrase: &str| {
        let length = phrase.split(' ').count();
        (words.len() >= at + length && phrase.split(' ').zip(&words[at..]).all(|(expected, word)| expected == word)).then_some(length)
    };
    while at < words.len() {
        if let Some((length, token)) = IDIOMS.iter().find_map(|(phrase, token)| starts(at, phrase).map(|length| (length, *token))) {
            out.extend(token.split(' ').map(str::to_string));
            at += length;
        } else if let Some(length) = COURTESIES.iter().find_map(|phrase| starts(at, phrase)) {
            at += length;
        } else {
            out.push(words[at].clone());
            at += 1;
        }
    }
    out
}

/// Les mots sans politesses, pour relire un nom (« tu peux me montrer la photo de Boris »).
pub fn bare(text: &str) -> String {
    bare_words(text).join(" ")
}

/// La musique est-elle nommée ? « Pause », « suivante » seuls visent l’écran.
pub fn names_music(said: &str) -> bool {
    const MUSIC: &str = "musique chanson chansons morceau morceaux piste titre playlist album zik spotify podcast radio disque lecture son music song songs track tracks playback musik lied titel wiedergabe musica cancion tema pista reproduccion canzone brano pezzo riproduzione";
    plain(said).iter().any(|word| MUSIC.split(' ').any(|known| known == word))
}
