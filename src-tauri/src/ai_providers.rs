//! Capacités d’IA : chacune tourne sur le service IA fourni avec Alfred, sur cet ordinateur (un modèle téléchargé
//! par la source des modèles, `model_files.rs`) ou sur un service compatible OpenAI choisi par l’utilisateur
//! (adresse, modèle, clé API), fonctionnalité par fonctionnalité, dans Réglages › Modèles.
//!
//! **Contrat** (voir `docs/capacites-ia.md`) : un point d’appel lit [`resolve`] (ou [`resolve_blocking`] dans un fil
//! bloquant) ; pour un module, [`resolve_for_module`]. `Provider::Local` : il garde son code local.
//! `Provider::Remote` / `Provider::Managed` : il appelle le client de ce module ([`embed`], [`transcribe`],
//! [`diarize`], [`speak`], [`chat`]) avec [`Provider::remote`], et ne demande aucun téléchargement.
//!
//! **Réglage de l’utilisateur** : `ai.provider.<capacité>` dans la base d’Alfred, `{ mode: "auto" | "local" |
//! "remote", remote: { baseUrl, model, format: "openai", voice } }`. Absent : `auto`, c’est-à-dire le service IA
//! d’Alfred s’il propose la capacité, sinon le modèle local, comme avant. Au premier démarrage, la reprise
//! (`upgrade`) écrit la place réelle de chaque capacité ; ensuite, rien ne passe en ligne sans un choix de l’utilisateur.
//!
//! **Service IA d’Alfred** (`service`) : fourni au déploiement, jamais dans le dépôt (voir [`ServiceConfig`]).
//!
//! **Clés API** : dans le trousseau (`ai-provider-<capacité>`, `ai-module-<module>-<capacité>`, `ai-service-key`).
//! Elles ne partent jamais vers l’interface (seulement `hasKey`), ni dans un journal, ni dans un message d’erreur
//! (même un message renvoyé par le service en est nettoyé). Elles ne partent qu’à l’hôte de l’adresse : les
//! redirections ne sont pas suivies.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use base64::Engine as _;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::error::{arg, opt_arg, AppError, AppResult};
use crate::state::AppState;

mod upgrade;
pub use upgrade::adopt_space;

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

impl Capability {
    pub const ALL: [Capability; 8] = [
        Capability::Embeddings,
        Capability::Transcription,
        Capability::Speech,
        Capability::Diarization,
        Capability::Ocr,
        Capability::Vision,
        Capability::Llm,
        Capability::Decisions,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Capability::Embeddings => "embeddings",
            Capability::Transcription => "transcription",
            Capability::Speech => "speech",
            Capability::Diarization => "diarization",
            Capability::Ocr => "ocr",
            Capability::Vision => "vision",
            Capability::Llm => "llm",
            Capability::Decisions => "decisions",
        }
    }

    pub fn parse(id: &str) -> AppResult<Self> {
        Self::ALL.into_iter().find(|capability| capability.id() == id).ok_or_else(|| {
            let known = Self::ALL.map(Capability::id).join(", ");
            AppError::new(format!("Capacité « {id} » inconnue ({known})."))
        })
    }

    /// Nom montré à l’utilisateur.
    pub fn label(self) -> &'static str {
        match self {
            Capability::Embeddings => crate::i18n::fr("Recherche par le sens"),
            Capability::Transcription => crate::i18n::fr("Transcription de la parole"),
            Capability::Speech => crate::i18n::fr("Voix d’Alfred"),
            Capability::Diarization => crate::i18n::fr("Reconnaissance des locuteurs"),
            Capability::Ocr => crate::i18n::fr("Lecture du texte des images"),
            Capability::Vision => crate::i18n::fr("Compréhension des images"),
            Capability::Llm => crate::i18n::fr("Modèle de langage"),
            Capability::Decisions => "Décisions",
        }
    }

    /// Alfred a un modèle local pour cette capacité.
    pub fn has_local(self) -> bool {
        !matches!(self, Capability::Llm)
    }

    fn setting(self) -> String {
        format!("ai.provider.{}", self.id())
    }

    fn secret(self) -> String {
        format!("ai-provider-{}", self.id())
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Fournisseurs
// ---------------------------------------------------------------------------------------------------------------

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

impl Provider {
    /// Le service à appeler, en distant ou fourni ; `None` en local.
    pub fn remote(&self) -> Option<&RemoteProvider> {
        match self {
            Provider::Local => None,
            Provider::Remote(remote) | Provider::Managed(remote) => Some(remote),
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            Provider::Local => "local",
            Provider::Remote(_) => "remote",
            Provider::Managed(_) => "managed",
        }
    }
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

impl std::fmt::Debug for RemoteProvider {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RemoteProvider")
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("api_key", &self.api_key.as_ref().map(|_| "•••"))
            .field("voice", &self.voice)
            .finish()
    }
}

impl RemoteProvider {
    /// Hôte (et port) de l’adresse, pour les messages.
    pub fn host(&self) -> String {
        crate::model_files::host(&self.base_url)
    }

    /// Identifiant stable du modèle distant : `remote:<hôte>/<modèle>`. La recherche par le sens le note avec son
    /// index ; un autre service ou un autre modèle fait recalculer l’index.
    pub fn id(&self) -> String {
        format!("remote:{}/{}", self.host(), self.model)
    }

    fn url(&self, path: &str) -> String {
        format!("{}/{}", self.base_url, path.trim_start_matches('/'))
    }
}

/// Chemins qu’un utilisateur colle souvent avec l’adresse : retirés, l’adresse de base suffit.
const PASTED_PATHS: [&str; 6] =
    ["/chat/completions", "/embeddings", "/audio/transcriptions", "/audio/speech", "/models", "/completions"];

/// Adresse d’un service : http ou https, sans identifiant ni `?`. Avec ou sans `/v1` : une adresse sans chemin
/// reçoit `/v1` (`https://api.openai.com` → `https://api.openai.com/v1`) ; un chemin donné est gardé tel quel
/// (`https://openrouter.ai/api/v1`, un proxy d’entreprise), moins un point d’appel collé par erreur.
pub fn normalize_base_url(text: &str) -> Result<String, String> {
    let mut base = crate::model_files::normalize_endpoint(text)
        .map_err(|message| {
            if message.ends_with("mettez le jeton dans son champ.") {
                crate::i18n::fr("L’adresse ne doit pas contenir d’identifiant ni de mot de passe : mettez la clé dans son champ.").to_string()
            } else {
                message
            }
        })?;
    for suffix in PASTED_PATHS {
        if let Some(stripped) = base.strip_suffix(suffix) {
            base = stripped.trim_end_matches('/').to_string();
        }
    }
    let parsed = url::Url::parse(&base).map_err(|_| format!("« {text} » n’est pas une adresse web (https://…)."))?;
    if parsed.path().trim_matches('/').is_empty() {
        base = format!("{}/v1", base.trim_end_matches('/'));
    }
    Ok(base)
}

// ---------------------------------------------------------------------------------------------------------------
// Service IA d’Alfred (configuration de déploiement)
// ---------------------------------------------------------------------------------------------------------------

/// Fichier de déploiement, dans le dossier de données d’Alfred ou à côté de l’application.
pub const SERVICE_FILE: &str = "ai-service.json";
/// Entrée du trousseau qui garde la clé du service (`{"key": …, "baseUrl": …}`).
const SERVICE_SECRET: &str = "ai-service-key";

/// Le service IA fourni avec Alfred : une adresse, une clé d’application et, par capacité, le modèle à demander.
///
/// D’où il vient, la première source qui donne une adresse l’emporte :
/// 1. les variables au lancement `ALFRED_AI_SERVICE_URL`, `ALFRED_AI_SERVICE_KEY`, `ALFRED_AI_SERVICE_MODELS`
///    (`transcription=whisper-large-v3,ocr=paddleocr`), `ALFRED_AI_SERVICE_NAME` ;
/// 2. le fichier `ALFRED_AI_SERVICE_CONFIG`, sinon `ai-service.json` dans le dossier de données, sinon à côté de
///    l’exécutable (ou dans `Resources` de l’app sur Mac) ;
/// 3. les mêmes variables, lues au build (`build.rs`) : la clé est alors dans le binaire, qui ne doit pas sortir de
///    l’entreprise.
///
/// Sans adresse, il n’y a pas de service : Alfred fonctionne en local, comme avant.
#[derive(Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct ServiceConfig {
    /// Nom montré à l’utilisateur ; défaut : « Service IA d’Alfred ».
    pub name: String,
    pub base_url: String,
    /// Clé d’application. Copiée au trousseau au lancement ; jamais montrée.
    pub key: Option<String>,
    /// Mode d’authentification : `app-key` (défaut, la clé ci-dessus) ou `none` (service sans clé, derrière le
    /// réseau de l’entreprise). D’autres modes (compte, SSO) pourront s’ajouter derrière [`service_auth`].
    pub auth: String,
    /// Modèle à demander par capacité (`"transcription": "whisper-large-v3"`). Une capacité absente n’est pas
    /// proposée par le service.
    pub models: BTreeMap<String, String>,
    /// Voix de la synthèse, s’il la propose.
    pub voice: String,
    /// Service de confiance (dans l’entreprise, sans fuite des données) : tous ses modèles comptent comme secrets
    /// (`ai_secret`), et servent aux modules secrets.
    pub secret: bool,
}

impl std::fmt::Debug for ServiceConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ServiceConfig")
            .field("name", &self.name)
            .field("base_url", &self.base_url)
            .field("key", &self.key.as_ref().map(|_| "•••"))
            .field("auth", &self.auth)
            .field("models", &self.models)
            .field("secret", &self.secret)
            .finish()
    }
}

impl ServiceConfig {
    pub fn display_name(&self) -> String {
        if self.name.trim().is_empty() { crate::i18n::fr("Service IA d’Alfred").into() } else { self.name.trim().to_string() }
    }

    fn model(&self, capability: Capability) -> Option<&str> {
        self.models.get(capability.id()).map(|model| model.trim()).filter(|model| !model.is_empty())
    }

    fn needs_key(&self) -> bool {
        self.auth != "none"
    }

    fn from_variables(get: impl Fn(&str) -> Option<String>) -> Option<Self> {
        let base_url = get("ALFRED_AI_SERVICE_URL")?;
        let models = get("ALFRED_AI_SERVICE_MODELS")
            .unwrap_or_default()
            .split(',')
            .filter_map(|pair| {
                let (capability, model) = pair.split_once('=')?;
                Some((capability.trim().to_string(), model.trim().to_string()))
            })
            .collect();
        Some(Self {
            name: get("ALFRED_AI_SERVICE_NAME").unwrap_or_default(),
            base_url,
            key: get("ALFRED_AI_SERVICE_KEY"),
            auth: get("ALFRED_AI_SERVICE_AUTH").unwrap_or_default(),
            models,
            voice: get("ALFRED_AI_SERVICE_VOICE").unwrap_or_default(),
            secret: get("ALFRED_AI_SERVICE_SECRET").is_some_and(|value| matches!(value.as_str(), "1" | "true" | "oui")),
        })
    }
}

fn variable(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|value| value.trim().to_string()).filter(|value| !value.is_empty())
}

/// Les variables lues au build (`build.rs` les déclare ; absentes du dépôt).
fn built_variable(name: &str) -> Option<String> {
    let value = match name {
        "ALFRED_AI_SERVICE_URL" => option_env!("ALFRED_AI_SERVICE_URL"),
        "ALFRED_AI_SERVICE_KEY" => option_env!("ALFRED_AI_SERVICE_KEY"),
        "ALFRED_AI_SERVICE_MODELS" => option_env!("ALFRED_AI_SERVICE_MODELS"),
        "ALFRED_AI_SERVICE_NAME" => option_env!("ALFRED_AI_SERVICE_NAME"),
        "ALFRED_AI_SERVICE_AUTH" => option_env!("ALFRED_AI_SERVICE_AUTH"),
        "ALFRED_AI_SERVICE_VOICE" => option_env!("ALFRED_AI_SERVICE_VOICE"),
        _ => None,
    };
    value.map(str::trim).filter(|value| !value.is_empty()).map(str::to_string)
}

fn service_files(data_dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    if let Some(path) = variable("ALFRED_AI_SERVICE_CONFIG") {
        files.push(std::path::PathBuf::from(path));
    }
    files.push(data_dir.join(SERVICE_FILE));
    if let Some(dir) = std::env::current_exe().ok().and_then(|exe| exe.parent().map(std::path::Path::to_path_buf)) {
        files.push(dir.join(SERVICE_FILE));
        files.push(dir.join("../Resources").join(SERVICE_FILE));
    }
    files
}

/// Lit la configuration du service : variables au lancement, fichier, puis variables du build.
fn read_service(data_dir: &std::path::Path) -> Option<ServiceConfig> {
    let from_file = || {
        service_files(data_dir).into_iter().find_map(|path| {
            let text = std::fs::read_to_string(&path).ok()?;
            match serde_json::from_str::<ServiceConfig>(&text) {
                Ok(config) => Some(config),
                Err(error) => {
                    log::warn!("service IA : {} illisible ({error})", path.display());
                    None
                }
            }
        })
    };
    ServiceConfig::from_variables(variable)
        .or_else(from_file)
        .or_else(|| ServiceConfig::from_variables(built_variable))
        .filter(|config| normalize_base_url(&config.base_url).is_ok())
}

fn service_slot() -> &'static Mutex<HashMap<std::path::PathBuf, Option<ServiceConfig>>> {
    static SLOT: OnceLock<Mutex<HashMap<std::path::PathBuf, Option<ServiceConfig>>>> = OnceLock::new();
    SLOT.get_or_init(Default::default)
}

/// Le service IA d’Alfred, lu une fois par dossier de données.
pub fn service(state: &AppState) -> Option<ServiceConfig> {
    let mut slot = service_slot().lock().ok()?;
    slot.entry(state.data_dir.clone()).or_insert_with(|| read_service(&state.data_dir)).clone()
}

/// Remplace la configuration du service (tests).
#[cfg(test)]
pub fn use_service(state: &AppState, config: Option<ServiceConfig>) {
    service_slot().lock().unwrap().insert(state.data_dir.clone(), config);
    clear_cache(state);
}

/// Au lancement : la clé fournie au déploiement est copiée au trousseau, avec l’adresse qu’elle accompagne. Ensuite,
/// Alfred la lit au trousseau. Sans effet si elle y est déjà. À appeler hors d’un fil asynchrone.
pub fn install_service_key(state: &AppState) -> AppResult<()> {
    let Some(config) = service(state) else { return Ok(()) };
    let Some(key) = config.key.as_deref().map(str::trim).filter(|key| !key.is_empty()) else { return Ok(()) };
    let base_url = normalize_base_url(&config.base_url).map_err(AppError::new)?;
    let wanted = json!({ "key": key, "baseUrl": base_url });
    if crate::vault::read_secret(SERVICE_SECRET)?.as_ref() != Some(&wanted) {
        crate::vault::write_secret(SERVICE_SECRET, &wanted)?;
    }
    Ok(())
}

/// Démarrage : copie la clé du service au trousseau, puis reprend les places de l’IA, en arrière-plan.
pub fn start(state: Arc<AppState>) {
    tokio::task::spawn_blocking(move || {
        if let Err(error) = install_service_key(&state) {
            log::warn!("service IA : {}", error.message);
        }
        // Un échec (trousseau fermé) ne change rien : les réglages d’avant servent, la reprise repart au prochain démarrage.
        if let Err(error) = upgrade::run(&state) {
            log::warn!("reprise des places de l’IA remise au prochain démarrage : {}", error.message);
        }
    });
}

/// L’authentification du service : la clé d’application, lue au trousseau (seulement avec son adresse), sinon
/// celle de la configuration. `Ok(None)` : pas de clé (mode `none`). `Err` : le service n’est pas prêt.
fn service_auth(config: &ServiceConfig, base_url: &str) -> AppResult<Option<String>> {
    if !config.needs_key() {
        return Ok(None);
    }
    let stored = crate::vault::read_secret(SERVICE_SECRET)?;
    let matches = stored.as_ref().and_then(|secret| secret.get("baseUrl")).and_then(Value::as_str) == Some(base_url);
    let key = crate::vault::field(stored.as_ref(), "key")
        .filter(|_| matches)
        .map(str::to_string)
        .or_else(|| config.key.clone().map(|key| key.trim().to_string()).filter(|key| !key.is_empty()));
    key.map(Some).ok_or_else(|| AppError::new(format!("{} n’a pas de clé d’application.", config.display_name())))
}

/// Le service IA d’Alfred pour `capability`, s’il la propose et qu’il est prêt (clé présente).
fn managed(state: &AppState, capability: Capability) -> AppResult<Option<RemoteProvider>> {
    let Some(config) = service(state) else { return Ok(None) };
    let Some(model) = config.model(capability) else { return Ok(None) };
    let base_url = normalize_base_url(&config.base_url).map_err(AppError::new)?;
    let Ok(api_key) = service_auth(&config, &base_url) else { return Ok(None) };
    Ok(Some(RemoteProvider { base_url, model: model.to_string(), api_key, voice: config.voice.clone() }))
}

// ---------------------------------------------------------------------------------------------------------------
// Réglages de l’utilisateur
// ---------------------------------------------------------------------------------------------------------------

/// Un choix rangé dans la base (global ou pour un module).
#[derive(Clone, Debug, Default, Deserialize, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
struct Stored {
    /// Fonctionnalité : `auto` (suit le réglage par défaut ; `default` à l’écran), `local`, `remote`, `managed` (le
    /// service IA d’Alfred). Réglage par défaut : `auto` (le service d’Alfred s’il existe, sinon cet ordinateur),
    /// `local`, `remote`, `managed`, et `here` après la reprise (cet ordinateur, sans que personne l’ait imposé : un
    /// service ajouté plus tard ne prend rien tout seul). Module : `auto` (proposition du module, puis la
    /// fonctionnalité), `capability` (la fonctionnalité, sans la proposition), `local`, `remote`, `publisher` (le
    /// service par défaut du module).
    mode: String,
    remote: Option<StoredRemote>,
    /// Fonctionnalité qui suit un réglage par défaut « API » : le modèle à demander à ce fournisseur.
    #[serde(skip_serializing_if = "String::is_empty")]
    default_model: String,
}

#[derive(Clone, Debug, Default, Deserialize, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
struct StoredRemote {
    base_url: String,
    model: String,
    format: String,
    /// Voix demandée au service (synthèse seulement) ; vide : celle du service.
    #[serde(skip_serializing_if = "String::is_empty")]
    voice: String,
    /// La clé est celle rangée pour l’hôte de l’adresse, commune à toutes les fonctionnalités chez ce fournisseur : la
    /// changer ici la change pour toutes. Posé par la reprise d’une fonctionnalité qui suivait l’API par défaut.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    shared_key: bool,
}

impl Stored {
    fn mode(&self) -> &str {
        match self.mode.as_str() {
            "local" | "remote" | "publisher" | "managed" | "capability" | "here" => &self.mode,
            // `default` (nom montré à l’écran) et l’ancien `auto` : suivre le niveau au-dessus.
            _ => "auto",
        }
    }
}

/// Où un choix est rangé : le réglage global d’une capacité, ou celui d’un module.
#[derive(Clone, Debug)]
enum Scope {
    /// Le réglage par défaut de toutes les fonctionnalités : mode et fournisseur d’API (adresse, clé), sans modèle.
    Default,
    Global(Capability),
    Module(String, Capability),
}

impl Scope {
    fn setting(&self) -> String {
        match self {
            Scope::Default => "ai.provider.default".into(),
            Scope::Global(capability) => capability.setting(),
            Scope::Module(module, capability) => format!("ai.module.{module}.{}", capability.id()),
        }
    }

    fn secret(&self) -> String {
        match self {
            Scope::Default => "ai-provider-default".into(),
            Scope::Global(capability) => capability.secret(),
            Scope::Module(module, capability) => format!("ai-module-{module}-{}", capability.id()),
        }
    }

    fn cache_key(&self, state: &AppState) -> (std::path::PathBuf, String) {
        (state.data_dir.clone(), self.setting())
    }
}

fn read_stored(state: &AppState, scope: &Scope) -> AppResult<Stored> {
    let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
    Ok(crate::app_db::get_typed(&db, &scope.setting())?.unwrap_or_default())
}

fn write_stored(state: &AppState, scope: &Scope, stored: &Stored) -> AppResult<()> {
    let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
    let value = if stored.mode() == "auto" && stored.remote.is_none() && stored.default_model.is_empty() {
        Value::Null
    } else {
        serde_json::to_value(stored)?
    };
    crate::app_db::set_setting(&db, &scope.setting(), &value)
}

fn key_of(scope: &Scope) -> AppResult<Option<String>> {
    let secret = crate::vault::read_secret(&scope.secret())?;
    Ok(crate::vault::field(secret.as_ref(), "key").map(str::to_string).filter(|key| !key.trim().is_empty()))
}

/// Entrée du trousseau d’une clé rangée pour un hôte : une seule clé OpenAI sert à toutes les fonctionnalités.
fn host_secret(base_url: &str) -> String {
    format!("ai-host-{}", crate::model_files::host(base_url))
}

/// La clé d’un choix : la sienne, sinon celle rangée pour l’hôte de son adresse. Elle ne part qu’à cet hôte.
fn key_for(scope: &Scope, base_url: &str) -> AppResult<Option<String>> {
    match key_of(scope)? {
        Some(key) => Ok(Some(key)),
        None => host_key(base_url),
    }
}

/// La clé rangée pour l’hôte de cette adresse.
fn host_key(base_url: &str) -> AppResult<Option<String>> {
    if base_url.trim().is_empty() {
        return Ok(None);
    }
    let secret = crate::vault::read_secret(&host_secret(base_url))?;
    Ok(crate::vault::field(secret.as_ref(), "key").map(str::to_string).filter(|key| !key.trim().is_empty()))
}

/// La clé d’un choix enregistré, pour cette adresse : celle de l’hôte quand elle est commune (`shared_key`).
fn choice_key(scope: &Scope, remote: Option<&StoredRemote>, base_url: &str) -> AppResult<Option<String>> {
    if remote.is_some_and(|remote| remote.shared_key) { host_key(base_url) } else { key_for(scope, base_url) }
}

/// Le service de l’utilisateur rangé dans ce choix, avec sa clé.
fn user_remote(scope: &Scope, stored: &Stored) -> AppResult<Option<RemoteProvider>> {
    let Some(remote) = stored.remote.as_ref() else { return Ok(None) };
    let Ok(base_url) = normalize_base_url(&remote.base_url) else { return Ok(None) };
    let api_key = choice_key(scope, Some(remote), &base_url)?.map(|key| key.trim().to_string());
    Ok(Some(RemoteProvider { base_url, model: remote.model.trim().to_string(), api_key, voice: remote.voice.trim().to_string() }))
}

/// Un service qu’on peut appeler : une adresse et un modèle.
fn usable(remote: RemoteProvider) -> Option<RemoteProvider> {
    (!remote.base_url.is_empty() && !remote.model.is_empty()).then_some(remote)
}

/// Fournisseurs déjà résolus (réglage global) : le trousseau n’est lu qu’une fois, pas à chaque lot de vecteurs.
/// Un changement de réglage vide le cache.
fn cache() -> &'static Mutex<HashMap<(std::path::PathBuf, String), Provider>> {
    static CACHE: OnceLock<Mutex<HashMap<(std::path::PathBuf, String), Provider>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

fn clear_cache(state: &AppState) {
    if let Ok(mut cache) = cache().lock() {
        cache.retain(|(dir, _), _| dir != &state.data_dir);
    }
}

/// Le fournisseur d’API du réglage par défaut, avec le modèle demandé par la fonctionnalité.
fn default_remote(stored: &Stored, model: &str) -> AppResult<Option<RemoteProvider>> {
    let Some(mut remote) = user_remote(&Scope::Default, stored)? else { return Ok(None) };
    remote.model = model.trim().to_string();
    Ok(usable(remote))
}

/// Où tourne une fonctionnalité d’après les réglages de l’utilisateur, et ce qui le décide : son propre choix
/// (`capability`), sinon le réglage par défaut (`default`), sinon le service IA d’Alfred (`service`). `None` :
/// rien d’utilisable à ce niveau (API incomplète, pas de service) ; le point d’appel décide de la suite.
fn decide_global(state: &AppState, capability: Capability) -> AppResult<(Option<Provider>, &'static str)> {
    let scope = Scope::Global(capability);
    let stored = read_stored(state, &scope)?;
    match stored.mode() {
        "local" => return Ok((Some(Provider::Local), "capability")),
        "remote" => return Ok((user_remote(&scope, &stored)?.and_then(usable).map(Provider::Remote), "capability")),
        "managed" => return Ok((managed(state, capability)?.map(Provider::Managed), "service")),
        _ => {}
    }
    let default = read_stored(state, &Scope::Default)?;
    match default.mode() {
        "local" => Ok((Some(Provider::Local), "default")),
        "remote" => Ok((default_remote(&default, &stored.default_model)?.map(Provider::Remote), "default")),
        // Personne n’a choisi : cet ordinateur, jamais un service arrivé après la reprise.
        "here" => Ok((None, "default")),
        _ => Ok((managed(state, capability)?.map(Provider::Managed), "service")),
    }
}

/// Réglage de l’utilisateur pour une fonctionnalité, réglage par défaut compris. Rien d’utilisable : cet
/// ordinateur (le point d’appel garde son message d’installation).
fn resolve_global(state: &AppState, capability: Capability) -> AppResult<Provider> {
    let scope = Scope::Global(capability);
    if let Some(provider) = cache().lock().ok().and_then(|cache| cache.get(&scope.cache_key(state)).cloned()) {
        return Ok(provider);
    }
    let provider = decide_global(state, capability)?.0.unwrap_or(Provider::Local);
    if let Ok(mut cache) = cache().lock() {
        cache.insert(scope.cache_key(state), provider.clone());
    }
    Ok(provider)
}

/// La capacité passe-t-elle par un service ? Sans lire le trousseau : pour un état affiché depuis un fil
/// asynchrone. Le service IA d’Alfred compte dès qu’il propose la capacité.
pub fn uses_service(state: &AppState, capability: Capability) -> bool {
    let scope = Scope::Global(capability);
    if let Some(provider) = cache().lock().ok().and_then(|cache| cache.get(&scope.cache_key(state)).cloned()) {
        return provider.remote().is_some();
    }
    let offered = || service(state).is_some_and(|config| config.model(capability).is_some());
    let Ok(stored) = read_stored(state, &scope) else { return false };
    match stored.mode() {
        "remote" => true,
        "local" => false,
        "managed" => offered(),
        _ => match read_stored(state, &Scope::Default).map(|default| default.mode().to_string()).as_deref() {
            Ok("local" | "here") | Err(_) => false,
            Ok("remote") => !stored.default_model.trim().is_empty(),
            Ok(_) => offered(),
        },
    }
}

/// Où tourne `capability`, pour un fil bloquant (`spawn_blocking`, fil à soi) : lit la base, et le trousseau en
/// distant. Ne jamais l’appeler sur un fil asynchrone : le trousseau peut attendre l’accord de l’utilisateur.
pub fn resolve_blocking(state: &AppState, capability: Capability) -> AppResult<Provider> {
    resolve_global(state, capability)
}

/// Où tourne `capability` : `Local`, `Remote` (le service de l’utilisateur) ou `Managed` (le service IA d’Alfred).
/// `Local` aussi quand le modèle local manque : le point d’appel garde alors son message d’installation.
pub async fn resolve(state: &Arc<AppState>, capability: Capability) -> AppResult<Provider> {
    let state = state.clone();
    crate::vault::blocking(move || resolve_global(&state, capability)).await
}

// ---------------------------------------------------------------------------------------------------------------
// Modules
// ---------------------------------------------------------------------------------------------------------------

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

/// Le modèle local de la capacité est-il installé et prêt ?
pub fn local_ready(state: &AppState, capability: Capability) -> bool {
    match capability {
        Capability::Embeddings => crate::module_semantic::serving(state),
        Capability::Ocr => crate::ocr::model_status(state)["status"] == "ready",
        Capability::Decisions => crate::decisions::model_status(state)["status"] == "ready",
        Capability::Transcription => crate::voice::dictation_ready(state),
        // La voix du système parle toujours.
        Capability::Speech => true,
        Capability::Vision => crate::vision::available() && crate::vision::model_status(state)["status"] == "ready",
        Capability::Diarization => crate::meetings::diarize::installed(state),
        Capability::Llm => false,
    }
}

/// Le service par défaut d’un module (`ai[].default` de son `module.json`).
fn publisher(need: &crate::space::AiNeed) -> Option<RemoteProvider> {
    let default = need.default.as_ref()?;
    let base_url = normalize_base_url(&default.base_url).ok()?;
    let api_key = if default.auth == "publisher-key" { default.key.clone().filter(|key| !key.trim().is_empty()) } else { None };
    Some(RemoteProvider { base_url, model: default.model.trim().to_string(), api_key, voice: String::new() })
}

/// Le modèle d’API recommandé par l’éditeur (`ai[].recommended`, `mode: "remote"`), s’il est utilisable : adresse
/// valable, modèle, clé présente quand l’authentification en demande une.
fn recommended_remote(need: &crate::space::AiNeed) -> Option<RemoteProvider> {
    let recommended = need.recommended.as_ref().filter(|recommended| recommended.mode == "remote")?;
    let base_url = normalize_base_url(&recommended.base_url).ok()?;
    let api_key = if recommended.auth == "publisher-key" {
        Some(recommended.key.clone().map(|key| key.trim().to_string()).filter(|key| !key.is_empty())?)
    } else {
        None
    };
    usable(RemoteProvider { base_url, model: recommended.model.trim().to_string(), api_key, voice: String::new() })
}

fn need_of(state: &AppState, module: &str, capability: Capability) -> Option<crate::space::AiNeed> {
    let manifest = state.try_space()?.module(module).ok()?;
    manifest.ai.into_iter().find(|need| need.capability == capability.id())
}

/// Services en ligne que des modules proposent et qui peuvent servir : ceux des modules installés avant la reprise, et
/// ceux que l’utilisateur a acceptés d’un clic. Absent avant la reprise : tout sert, comme avant.
const ONLINE_SETTING: &str = "ai.modules.online";

#[derive(Clone, Debug, Default, Deserialize, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
struct Online {
    /// `<module>/<capacité>@<hôte>` : une mise à jour du module qui vise un autre service attend un nouveau clic.
    agreed: BTreeSet<String>,
    /// Espaces déjà connus, injoignables pendant la reprise : leurs modules y entrent à leur prochaine ouverture.
    unread_spaces: BTreeSet<String>,
}

fn online_entry(module: &str, capability: Capability, remote: &RemoteProvider) -> String {
    format!("{module}/{}@{}", capability.id(), remote.host())
}

fn read_online(db: &rusqlite::Connection) -> AppResult<Option<Online>> {
    // Illisible n’est pas absent : sans ce réglage tout service proposé sert, illisible il attend le clic.
    crate::app_db::get_typed_or(db, ONLINE_SETTING, || Some(Online::default()))
}

/// Ce service proposé par un module attend-il le clic de l’utilisateur avant que le travail parte en ligne ?
fn waits_for_click(state: &AppState, module: &str, capability: Capability, remote: &RemoteProvider) -> AppResult<bool> {
    let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
    Ok(read_online(&db)?.is_some_and(|online| !online.agreed.contains(&online_entry(module, capability, remote))))
}

/// L’utilisateur choisit « Comme proposé par le module » : le service proposé peut servir.
fn agree(state: &AppState, module: &str, capability: Capability) -> AppResult<()> {
    let Some(remote) = need_of(state, module, capability).as_ref().and_then(recommended_remote) else { return Ok(()) };
    let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
    let Some(mut online) = read_online(&db)? else { return Ok(()) };
    if online.agreed.insert(online_entry(module, capability, &remote)) {
        crate::app_db::set_setting(&db, ONLINE_SETTING, &serde_json::to_value(online)?)?;
    }
    Ok(())
}

/// Où tourne `capability` pour `module`, avec ce qui le décide. Ordre : le choix forcé par l’utilisateur pour ce
/// module, puis le modèle recommandé par le module (`recommended`), puis le réglage de la fonctionnalité et le
/// réglage par défaut (dont le service IA d’Alfred), puis le modèle local installé, puis le service par défaut du
/// module (`default`). Une recommandation inutilisable (clé absente, adresse invalide, modèle local absent) passe
/// à la suite, comme un service en ligne proposé par un module nouveau, tant que l’utilisateur ne l’a pas accepté
/// ([`ONLINE_SETTING`]). Rien d’utilisable : `None`.
fn decide_for_module(state: &AppState, module: &str, capability: Capability) -> AppResult<(Option<Provider>, &'static str)> {
    // Module secret : un fournisseur public est écarté à chaque niveau, comme s’il n’était pas réglé (`ai_secret`).
    let secret = module != MEMORY_SCOPE && crate::ai_secret::module_secret(state, module);
    let accept = |provider: &Provider| !secret || crate::ai_secret::provider_secret(state, provider);
    let found = |provider: Option<Provider>, via: &'static str| provider.filter(|provider| accept(provider)).map(|provider| (Some(provider), via));
    let scope = Scope::Module(module.to_string(), capability);
    let need = need_of(state, module, capability);
    let chosen = read_stored(state, &scope)?;
    match chosen.mode() {
        "local" => return Ok((Some(Provider::Local), "module")),
        "remote" => {
            if let Some(decided) = found(user_remote(&scope, &chosen)?.and_then(usable).map(Provider::Remote), "module") {
                return Ok(decided);
            }
        }
        "publisher" => {
            if let Some(decided) = found(need.as_ref().and_then(publisher).map(Provider::Remote), "publisher") {
                return Ok(decided);
            }
        }
        _ => {}
    }
    let agreed = |remote: Option<RemoteProvider>| -> AppResult<Option<Provider>> {
        let Some(remote) = remote else { return Ok(None) };
        Ok((!waits_for_click(state, module, capability, &remote)?).then_some(Provider::Remote(remote)))
    };
    if chosen.mode() != "capability" {
        if let Some(decided) = found(agreed(need.as_ref().and_then(recommended_remote))?, "recommended") {
            return Ok(decided);
        }
        let local_recommended = need.as_ref().and_then(|need| need.recommended.as_ref()).is_some_and(|recommended| recommended.mode == "local");
        if local_recommended && local_ready(state, capability) {
            return Ok((Some(Provider::Local), "recommended"));
        }
    }
    // La mémoire est activée d’office (AP-131) : elle ne prend le modèle d’Alfred qu’une fois permis par l’utilisateur.
    if module == MEMORY_SCOPE && chosen.mode() != "capability" && !crate::memory::settings::load(state)?.online {
        return Ok((None, "none"));
    }
    let (general, via) = decide_global(state, capability)?;
    if let Some(decided) = found(general, via) {
        return Ok(decided);
    }
    if local_ready(state, capability) {
        return Ok((Some(Provider::Local), "local"));
    }
    if let Some(decided) = found(agreed(need.as_ref().and_then(publisher))?, "publisher") {
        return Ok(decided);
    }
    Ok((None, if secret { "secret" } else { "none" }))
}

/// Les estampilles « secret » ont changé : les fournisseurs déjà résolus sont relus, l’index du sens se revoit.
pub fn secrets_changed(state: &AppState) {
    clear_cache(state);
    crate::module_semantic::provider_changed();
    state.emit("ai:providers", Value::Null);
}

/// Le module déclare-t-il cette capacité (`ai` de son `module.json`) ?
pub fn declares(state: &AppState, module: &str, capability: Capability) -> bool {
    need_of(state, module, capability).is_some()
}

/// Où tourne `capability` pour `module` (fil bloquant). Rien d’utilisable : l’erreur [`setup_needed`].
pub fn resolve_for_module_blocking(state: &AppState, module: &str, capability: Capability) -> AppResult<Provider> {
    match decide_for_module(state, module, capability)? {
        (Some(provider), _) => Ok(provider),
        (None, "secret") => Err(crate::ai_secret::refused(
            module,
            &crate::i18n::fr(format!("{} n’a aucun modèle secret pour lui (local, ou API estampillée secrète).", capability.label())),
        )),
        (None, _) => Err(setup_needed(module, capability)),
    }
}

/// Réglage propre à la consolidation de la mémoire (`memory/`), séparé du modèle du chat : rangé comme le choix d’un
/// module, sous un identifiant réservé qu’aucun module de l’espace ne peut prendre (`valid_id` refuse le `_`).
pub const MEMORY_SCOPE: &str = "_memoire";

/// Le modèle de langage de la consolidation et ce qui le décide. À appeler hors d’un fil asynchrone (trousseau).
pub fn memory_model(state: &AppState) -> AppResult<Value> {
    let capability = Capability::Llm;
    let scope = Scope::Module(MEMORY_SCOPE.to_string(), capability);
    let chosen = read_stored(state, &scope)?;
    let (provider, via) = decide_for_module(state, MEMORY_SCOPE, capability)?;
    let remote = provider.as_ref().and_then(Provider::remote);
    Ok(json!({
        "mode": chosen.mode(),
        "baseUrl": chosen.remote.as_ref().map(|remote| remote.base_url.clone()).unwrap_or_default(),
        "model": chosen.remote.as_ref().map(|remote| remote.model.clone()).unwrap_or_default(),
        "hasKey": key_of(&scope)?.is_some(),
        "via": via,
        "ready": remote.is_some(),
        "host": remote.map(RemoteProvider::host),
        "effectiveModel": remote.map(|remote| remote.model.clone()),
        "service": service(state).filter(|config| config.model(capability).is_some()).map(|config| config.display_name()),
    }))
}

/// Enregistre le modèle de la consolidation : `auto` (le modèle de langage d’Alfred), `remote` (adresse, modèle, clé).
pub fn set_memory_model(state: &AppState, args: &Value) -> AppResult<Value> {
    save_choice(state, &Scope::Module(MEMORY_SCOPE.to_string(), Capability::Llm), args)?;
    crate::memory::settings::allow_online(state)?;
    state.emit("ai:providers", json!({ "capability": Capability::Llm.id() }));
    memory_model(state)
}

/// Le service qui rédige la consolidation ; aucun : `None` (la consolidation se fait sans rédaction).
pub fn memory_writer(state: &AppState) -> AppResult<Option<RemoteProvider>> {
    Ok(decide_for_module(state, MEMORY_SCOPE, Capability::Llm)?.0.and_then(|provider| provider.remote().cloned()))
}

/// Où tourne `capability` pour `module`. Rien d’utilisable : l’erreur [`setup_needed`].
pub async fn resolve_for_module(state: &Arc<AppState>, capability: Capability, module: &str) -> AppResult<Provider> {
    let (state, module) = (state.clone(), module.to_string());
    crate::vault::blocking(move || resolve_for_module_blocking(&state, &module, capability)).await
}

/// Les étapes « IA » de la configuration d’un module (`setup.rs`) : une par capacité déclarée, avec ce qui la
/// fait tourner, ou ce qui manque. À appeler hors d’un fil asynchrone.
pub fn module_steps(state: &AppState, manifest: &crate::space::ModuleManifest) -> Vec<Value> {
    let secret = manifest.id != MEMORY_SCOPE && crate::ai_secret::module_secret(state, &manifest.id);
    manifest
        .ai
        .iter()
        .filter_map(|need| {
            let capability = Capability::parse(&need.capability).ok()?;
            let (provider, via) = decide_for_module(state, &manifest.id, capability).unwrap_or((None, "none"));
            let scope = Scope::Module(manifest.id.clone(), capability);
            let chosen = read_stored(state, &scope).unwrap_or_default();
            let chosen_url = chosen.remote.as_ref().map(|remote| remote.base_url.clone()).unwrap_or_default();
            let has_key = key_for(&scope, &chosen_url).ok().flatten().is_some();
            // Ce que donne le réglage de la fonctionnalité (et le réglage par défaut), pour le dire à l’écran.
            let general = decide_shown(state, capability).0;
            // Le modèle local nommé : « sur cet ordinateur (Parakeet Ultra) », jamais un autre à sa place.
            let model_of = |provider: Option<&Provider>| match provider {
                Some(Provider::Local) => local_model_label(state, capability),
                provider => provider.and_then(Provider::remote).map(|remote| remote.model.clone()),
            };
            // Un service en ligne proposé, pas encore accepté : `waiting`. Le travail ne part pas en ligne avant le clic.
            let waiting = |remote: Option<RemoteProvider>| {
                remote.is_some_and(|remote| waits_for_click(state, &manifest.id, capability, &remote).unwrap_or(true))
            };
            let recommended = need.recommended.as_ref().map(|recommended| {
                json!({
                    "mode": recommended.mode,
                    "host": (recommended.mode == "remote").then(|| crate::model_files::host(&recommended.base_url)),
                    "model": recommended.model,
                    "usable": if recommended.mode == "remote" { recommended_remote(need).is_some() } else { local_ready(state, capability) },
                    "waiting": waiting(recommended_remote(need)),
                })
            });
            let local = local_ready(state, capability);
            let local_installable = capability.has_local() && matches!(capability, Capability::Embeddings | Capability::Ocr | Capability::Decisions);
            Some(json!({
                "key": format!("{}/ai:{}", manifest.id, capability.id()),
                "module": manifest.id,
                "capability": capability.id(),
                "label": if need.label.is_empty() { capability.label().to_string() } else { need.label.clone() },
                "help": need.help,
                "optional": !need.required,
                "state": if provider.is_some() { "ready" } else { "missing" },
                "via": via,
                // Module secret : seuls les modèles secrets servent ; `providerSecret` dit si celui qui sert l’est.
                "secret": secret,
                "providerSecret": provider.as_ref().map(|provider| crate::ai_secret::provider_secret(state, provider)),
                "provider": provider.as_ref().map(Provider::kind),
                "model": model_of(provider.as_ref()),
                "host": provider.as_ref().and_then(Provider::remote).map(RemoteProvider::host),
                "service": service(state).filter(|config| config.model(capability).is_some()).map(|config| config.display_name()),
                "localReady": local,
                "localInstallable": local_installable,
                "publisher": need.default.as_ref().map(|default| json!({
                    "host": crate::model_files::host(&default.base_url),
                    "model": default.model,
                    "waiting": waiting(publisher(need)),
                })),
                "recommended": recommended,
                "general": {
                    "secret": general.as_ref().map(|provider| crate::ai_secret::provider_secret(state, provider)),
                    "provider": general.as_ref().map(Provider::kind),
                    "host": general.as_ref().and_then(Provider::remote).map(RemoteProvider::host),
                    "model": model_of(general.as_ref()),
                },
                "choice": {
                    "mode": chosen.mode(),
                    "baseUrl": chosen.remote.as_ref().map(|remote| remote.base_url.clone()).unwrap_or_default(),
                    "model": chosen.remote.as_ref().map(|remote| remote.model.clone()).unwrap_or_default(),
                    "hasKey": has_key,
                },
            }))
        })
        .collect()
}

/// Avertissements pour l’éditeur d’un module : une clé fournie dans `module.json` se lit par quiconque l’installe.
pub fn module_warnings(manifest: &crate::space::ModuleManifest) -> Vec<String> {
    let mut warnings = Vec::new();
    for need in &manifest.ai {
        let fields = [
            ("default", need.default.as_ref().is_some_and(|default| default.auth == "publisher-key")),
            ("recommended", need.recommended.as_ref().is_some_and(|recommended| recommended.auth == "publisher-key")),
        ];
        for (field, flagged) in fields {
            if flagged {
                warnings.push(crate::i18n::fr(format!(
                    "« {} » : la clé API de `ai[].{field}` est lisible par toute personne qui installe le module. Préférez le service IA d’Alfred ou un proxy sans clé (`auth: \"none\"`), avec un quota et une clé renouvelable côté service.",
                    need.capability
                )));
            }
        }
    }
    warnings
}

/// Erreurs de `ai` dans `module.json`, pour `check` : capacité inconnue, recommandation mal formée.
pub fn manifest_problems(manifest: &crate::space::ModuleManifest) -> Vec<String> {
    let mut problems = Vec::new();
    if !matches!(manifest.confidentiality.trim(), "" | "public" | "secret") {
        problems.push(crate::i18n::fr(format!("`confidentiality` « {} » inconnu : « public » (par défaut) ou « secret ».", manifest.confidentiality)));
    }
    for need in &manifest.ai {
        if let Err(error) = Capability::parse(&need.capability) {
            problems.push(format!("`ai[].capability` : {}", error.message));
            continue;
        }
        let Some(recommended) = need.recommended.as_ref() else { continue };
        let at = crate::i18n::fr(format!("`ai[].recommended` de « {} »", need.capability));
        match recommended.mode.as_str() {
            "remote" => {
                if let Err(message) = normalize_base_url(&recommended.base_url) {
                    problems.push(format!("{at} : `baseUrl` invalide ({message})."));
                }
                if recommended.model.trim().is_empty() {
                    problems.push(crate::i18n::fr(format!("{at} : `model` manque (le modèle à demander à l’API).")));
                }
                match recommended.auth.as_str() {
                    "" | "none" => {}
                    "publisher-key" if recommended.key.as_deref().is_some_and(|key| !key.trim().is_empty()) => {}
                    "publisher-key" => problems.push(format!("{at} : `auth: \"publisher-key\"` demande `key`.")),
                    other => problems.push(crate::i18n::fr(format!("{at} : `auth` « {other} » inconnu (`none` ou `publisher-key`)."))),
                }
            }
            "local" => {
                if Capability::parse(&need.capability).is_ok_and(|capability| !capability.has_local()) {
                    problems.push(crate::i18n::fr(format!("{at} : Alfred n’a pas de modèle local pour « {} » ; recommandez une API.", need.capability)));
                }
            }
            other => problems.push(crate::i18n::fr(format!("{at} : `mode` « {other} » inconnu (`remote` ou `local`)."))),
        }
    }
    problems
}

/// La consolidation de la mémoire se règle comme un module : son « manifeste », pour la section « Par module ».
fn memory_manifest() -> crate::space::ModuleManifest {
    crate::space::ModuleManifest {
        id: MEMORY_SCOPE.into(),
        name: crate::i18n::tr("Mémoire d’Alfred"),
        ai: vec![crate::space::AiNeed {
            capability: Capability::Llm.id().into(),
            required: false,
            label: crate::i18n::tr("Consolidation de la mémoire"),
            help: crate::i18n::tr("Rédige les synthèses et met à jour les fiches ; reçoit des extraits de votre mémoire."),
            ..Default::default()
        }],
        ..Default::default()
    }
}

/// Ce que chaque module installé utilise pour ses fonctionnalités d’IA, en un appel (Réglages, « Par module ») :
/// la mémoire d’Alfred d’abord, puis les modules qui déclarent `ai`. Le trousseau est lu hors du fil asynchrone.
async fn module_providers(state: &Arc<AppState>) -> AppResult<Value> {
    let state = state.clone();
    crate::vault::blocking(move || {
        let mut manifests = vec![memory_manifest()];
        if let Some(space) = state.try_space() {
            manifests.extend(space.module_ids().iter().filter_map(|id| space.module(id).ok()).filter(|module| !module.ai.is_empty()));
        }
        let modules: Vec<Value> = manifests
            .iter()
            .map(|manifest| {
                json!({
                    "module": manifest.id,
                    "name": if manifest.name.is_empty() { manifest.id.clone() } else { manifest.name.clone() },
                    "secret": manifest.id != MEMORY_SCOPE && crate::ai_secret::module_secret(&state, &manifest.id),
                    "declaredSecret": crate::ai_secret::declared_secret(manifest),
                    "steps": module_steps(&state, manifest),
                    "warnings": module_warnings(manifest),
                })
            })
            .collect();
        Ok(json!({ "modules": modules }))
    })
    .await
}

// ---------------------------------------------------------------------------------------------------------------
// Commandes
// ---------------------------------------------------------------------------------------------------------------

/// État local d’une capacité : le modèle téléchargé par Alfred, s’il en a un.
fn local_status(state: &AppState, capability: Capability) -> Value {
    let model = match capability {
        Capability::Embeddings => Some(crate::module_semantic::model_status(state)),
        Capability::Ocr => Some(crate::ocr::model_status(state)),
        Capability::Decisions => Some(crate::decisions::model_status(state)),
        _ => None,
    };
    json!({
        "available": capability.has_local(),
        "ready": local_ready(state, capability),
        "status": model.as_ref().map(|model| model["status"].clone()).unwrap_or(Value::Null),
        "sizeMb": model.as_ref().map(|model| model["sizeMb"].clone()).unwrap_or(Value::Null),
        "model": model.as_ref().map(|model| model["model"].clone()).unwrap_or(Value::Null),
    })
}

/// Le mode d’un choix tel que l’écran le nomme : `default` pour « suit le niveau au-dessus ».
fn shown_mode(stored: &Stored) -> &str {
    match stored.mode() {
        "auto" => "default",
        mode => mode,
    }
}

/// Ce que donne le réglage de la fonctionnalité, tel que l’écran le montre. Réglage par défaut jamais touché (`auto`)
/// et pas de service d’Alfred pour cette fonctionnalité, ou places reprises (`here`) : le défaut est cet ordinateur,
/// comme l’écran le dit ; la fonctionnalité qui le suit n’est pas « à configurer ».
fn decide_shown(state: &AppState, capability: Capability) -> (Option<Provider>, &'static str) {
    let (decided, via) = decide_global(state, capability).unwrap_or((None, "none"));
    let is = |scope: &Scope, mode: &str| read_stored(state, scope).is_ok_and(|stored| stored.mode() == mode);
    let nobody_chose = || is(&Scope::Global(capability), "auto") && (is(&Scope::Default, "here") || (via == "service" && is(&Scope::Default, "auto")));
    if decided.is_none() && capability.has_local() && nobody_chose() {
        return (Some(Provider::Local), "default");
    }
    (decided, via)
}

/// Le nom du modèle local d’une fonctionnalité (celui choisi, même s’il manque encore), pour le dire à l’écran.
pub fn local_model_label(state: &AppState, capability: Capability) -> Option<String> {
    match capability {
        Capability::Transcription => {
            let wanted = crate::ai_local::read_wanted(state, capability)
                .and_then(|id| crate::voice::dictation_models::find(&id).map(|level| level.label.to_string()));
            wanted.or_else(|| crate::voice::dictation_choice(state).ok().map(|choice| choice.label))
        }
        _ => local_status(state, capability)["model"].as_str().map(str::to_string),
    }
}

fn status_of(state: &AppState, capability: Capability, stored: &Stored, has_key: bool) -> Value {
    let remote = stored.remote.clone().unwrap_or_default();
    let (decided, via) = decide_shown(state, capability);
    let effective = decided.clone().unwrap_or(Provider::Local);
    let offered = service(state).and_then(|config| config.model(capability).map(|model| (config.display_name(), model.to_string())));
    json!({
        "capability": capability.id(),
        "label": capability.label(),
        "mode": shown_mode(stored),
        "baseUrl": remote.base_url,
        "model": remote.model,
        "voice": remote.voice,
        "defaultModel": stored.default_model,
        "format": "openai",
        "hasKey": has_key,
        // La clé est commune aux fonctionnalités chez ce fournisseur : la changer ici la change pour toutes.
        "sharedKey": stored.remote.as_ref().is_some_and(|remote| remote.shared_key),
        "effective": effective.kind(),
        // Ce qui décide (`capability`, `default`, `service`) ; `complete` faux : l’API choisie n’est pas complète.
        "via": via,
        "complete": decided.is_some(),
        "effectiveHost": effective.remote().map(RemoteProvider::host),
        "effectiveModel": effective.remote().map(|remote| remote.model.clone()),
        "service": offered.as_ref().map(|(name, model)| json!({ "name": name, "model": model, "ready": matches!(effective, Provider::Managed(_)) })),
        "local": local_status(state, capability),
    })
}

/// Le réglage par défaut : son mode et son fournisseur d’API (jamais la clé).
fn default_status(state: &AppState) -> AppResult<Value> {
    let stored = read_stored(state, &Scope::Default)?;
    let remote = stored.remote.clone().unwrap_or_default();
    let has_key = key_for(&Scope::Default, &remote.base_url)?.is_some();
    let service = service(state).map(|config| config.display_name());
    // `auto` : le service d’Alfred s’il existe (montré comme une API), sinon cet ordinateur.
    let effective = match stored.mode() {
        "auto" if service.is_some() => "managed",
        "auto" | "here" => "local",
        mode => mode,
    };
    Ok(json!({
        "mode": if stored.mode() == "here" { "local" } else { stored.mode() },
        "effective": effective,
        "baseUrl": remote.base_url,
        "host": (!remote.base_url.is_empty()).then(|| crate::model_files::host(&remote.base_url)),
        "hasKey": has_key,
    }))
}

/// État de toutes les capacités, pour Réglages : jamais la valeur d’une clé, seulement sa présence. Le trousseau
/// est lu en une fois, hors du fil asynchrone.
async fn providers(state: &Arc<AppState>) -> AppResult<Value> {
    let state = state.clone();
    crate::vault::blocking(move || {
        let list = Capability::ALL
            .into_iter()
            .map(|capability| {
                let scope = Scope::Global(capability);
                let stored = read_stored(&state, &scope)?;
                let url = stored.remote.as_ref().map(|remote| remote.base_url.clone()).unwrap_or_default();
                Ok(status_of(&state, capability, &stored, choice_key(&scope, stored.remote.as_ref(), &url)?.is_some()))
            })
            .collect::<AppResult<Vec<Value>>>()?;
        let service = service(&state).map(|config| json!({ "name": config.display_name(), "host": crate::model_files::host(&config.base_url) }));
        Ok(json!({ "providers": list, "service": service, "default": default_status(&state)? }))
    })
    .await
}

/// Lit un choix envoyé par l’interface : `mode`, `remote: { baseUrl, model, voice }`, et pour une fonctionnalité
/// qui suit le réglage par défaut, `defaultModel`.
fn given_choice(args: &Value, scope: &Scope) -> AppResult<Stored> {
    let mode: String = arg(args, "mode")?;
    let mode = if mode == "default" { "auto".to_string() } else { mode };
    let allowed: &[&str] = match scope {
        Scope::Default => &["auto", "local", "remote", "managed"],
        Scope::Global(_) => &["auto", "local", "remote", "managed"],
        Scope::Module(..) => &["auto", "capability", "local", "remote", "publisher"],
    };
    if !allowed.contains(&mode.as_str()) {
        return Err(AppError::new(format!("Mode « {mode} » inconnu ({}).", allowed.join(", "))));
    }
    let default_model: String = opt_arg::<String>(args, "defaultModel")?.unwrap_or_default().trim().to_string();
    if mode != "remote" {
        return Ok(Stored { mode, remote: None, default_model });
    }
    #[derive(Deserialize, Default)]
    #[serde(rename_all = "camelCase", default)]
    struct Given {
        base_url: String,
        model: String,
        voice: String,
    }
    let given: Given = opt_arg(args, "remote")?.unwrap_or_default();
    let base_url = normalize_base_url(&given.base_url).map_err(AppError::new)?;
    // Le réglage par défaut n’a pas de modèle : chaque fonctionnalité choisit le sien chez ce fournisseur.
    if given.model.trim().is_empty() && !matches!(scope, Scope::Default) {
        return Err(AppError::new("Indiquez le nom du modèle du service (par exemple « whisper-1 »)."));
    }
    Ok(Stored {
        mode,
        remote: Some(StoredRemote { base_url, model: given.model.trim().to_string(), format: "openai".into(), voice: given.voice.trim().to_string(), shared_key: false }),
        default_model,
    })
}

/// Range un choix et sa clé. `key` absente : inchangée ; nulle ou vide : effacée. Une clé saisie est aussi rangée
/// pour l’hôte de l’adresse : les autres fonctionnalités chez ce fournisseur la reprennent. Quitter « API » garde
/// l’adresse et la clé, pour y revenir ; `defaultModel` absent : inchangé.
fn save_choice(state: &AppState, scope: &Scope, args: &Value) -> AppResult<()> {
    let mut stored = given_choice(args, scope)?;
    let previous = read_stored(state, scope)?;
    let shared = previous.remote.as_ref().is_some_and(|remote| remote.shared_key);
    match stored.remote.as_mut() {
        Some(remote) => remote.shared_key = shared,
        None => stored.remote = previous.remote,
    }
    if args.get("defaultModel").is_none() {
        stored.default_model = previous.default_model;
    }
    write_stored(state, scope, &stored)?;
    if let Some(key) = args.get("key") {
        match key.as_str().map(str::trim).filter(|text| !text.is_empty()) {
            text if shared => save_shared_key(state, stored.remote.as_ref().map(|remote| remote.base_url.as_str()).unwrap_or_default(), text)?,
            Some(text) => {
                crate::vault::write_secret(&scope.secret(), &json!({ "key": text }))?;
                if let Some(remote) = stored.remote.as_ref().filter(|remote| !remote.base_url.is_empty()) {
                    crate::vault::write_secret(&host_secret(&remote.base_url), &json!({ "key": text }))?;
                }
            }
            None => {
                // La clé effacée l’est aussi pour son hôte, si c’est elle qui y est rangée.
                let removed = key_of(scope)?;
                if let (Some(removed), Some(remote)) = (removed, stored.remote.as_ref().filter(|remote| !remote.base_url.is_empty())) {
                    let host = host_secret(&remote.base_url);
                    let secret = crate::vault::read_secret(&host)?;
                    if crate::vault::field(secret.as_ref(), "key") == Some(removed.as_str()) {
                        crate::vault::delete_secret(&host)?;
                    }
                }
                crate::vault::delete_secret(&scope.secret())?;
            }
        }
    }
    clear_cache(state);
    Ok(())
}

/// Range (ou efface) la clé commune d’une adresse. Le réglage par défaut chez ce fournisseur, s’il avait la même, suit.
fn save_shared_key(state: &AppState, base_url: &str, key: Option<&str>) -> AppResult<()> {
    if base_url.is_empty() {
        return Ok(());
    }
    let previous = host_key(base_url)?;
    let default = read_stored(state, &Scope::Default)?.remote.unwrap_or_default();
    let follows = crate::model_files::host(&default.base_url) == crate::model_files::host(base_url) && previous.is_some() && key_of(&Scope::Default)? == previous;
    let mut entries = vec![host_secret(base_url)];
    if follows {
        entries.push(Scope::Default.secret());
    }
    for entry in entries {
        match key {
            Some(text) => crate::vault::write_secret(&entry, &json!({ "key": text }))?,
            None => crate::vault::delete_secret(&entry)?,
        }
    }
    Ok(())
}

/// Enregistre le choix d’une fonctionnalité (`capability`), ou le réglage par défaut (`capability: "default"`) :
/// `default` (suivre le niveau au-dessus), `local`, `remote` (`remote: { baseUrl, model, voice }`) ou `managed`.
async fn set_provider(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let id: String = arg(args, "capability")?;
    let capability = if id == "default" { None } else { Some(Capability::parse(&id)?) };
    let (worker, args) = (state.clone(), args.clone());
    let status = crate::vault::blocking(move || match capability {
        None => {
            save_choice(&worker, &Scope::Default, &args)?;
            default_status(&worker)
        }
        Some(capability) => {
            let scope = Scope::Global(capability);
            save_choice(&worker, &scope, &args)?;
            let stored = read_stored(&worker, &scope)?;
            let url = stored.remote.as_ref().map(|remote| remote.base_url.clone()).unwrap_or_default();
            Ok(status_of(&worker, capability, &stored, choice_key(&scope, stored.remote.as_ref(), &url)?.is_some()))
        }
    })
    .await?;
    match capability {
        Some(capability) => changed(state, capability).await,
        // Le réglage par défaut touche toutes les fonctionnalités qui le suivent.
        None => {
            for capability in Capability::ALL {
                changed(state, capability).await;
            }
        }
    }
    Ok(status)
}

/// Enregistre le choix d’un module pour une capacité : `auto` (sa proposition, puis la fonctionnalité),
/// `capability` (la fonctionnalité), `local`, `remote` ou `publisher` (le service par défaut du module). Rend ses
/// étapes de configuration à jour. La mémoire d’Alfred (`_memoire`) se règle de même.
async fn set_module_provider(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let capability = Capability::parse(&arg::<String>(args, "capability")?)?;
    let module: String = arg(args, "module")?;
    if module != MEMORY_SCOPE && !crate::space::valid_id(&module) {
        return Err(AppError::new(format!("Module « {module} » invalide.")));
    }
    let (worker, args) = (state.clone(), args.clone());
    let steps = crate::vault::blocking(move || {
        save_choice(&worker, &Scope::Module(module.clone(), capability), &args)?;
        if module == MEMORY_SCOPE {
            crate::memory::settings::allow_online(&worker)?;
        }
        if args["mode"] == "auto" {
            agree(&worker, &module, capability)?;
        }
        let manifest = if module == MEMORY_SCOPE { memory_manifest() } else { worker.space()?.module(&module)? };
        Ok(module_steps(&worker, &manifest))
    })
    .await?;
    changed(state, capability).await;
    Ok(json!({ "steps": steps }))
}

/// Ce qui suit un changement : la voix se refait avec le nouveau fournisseur, la recherche par le sens recalcule son
/// index si le modèle a changé.
async fn changed(state: &Arc<AppState>, capability: Capability) {
    match capability {
        Capability::Transcription | Capability::Speech => crate::voice::reload(state).await,
        Capability::Embeddings => crate::module_semantic::provider_changed(),
        _ => {}
    }
    state.emit("ai:providers", json!({ "capability": capability.id() }));
}

/// Les valeurs d’un essai ou d’une liste de modèles, lues dans les arguments puis dans les réglages.
struct Probe {
    scope: Scope,
    capability: Capability,
    mode: Option<String>,
    base_url: Option<String>,
    model: Option<String>,
    typed_key: Option<String>,
}

impl Probe {
    fn read(args: &Value) -> AppResult<Self> {
        let id: String = arg(args, "capability")?;
        let module: Option<String> = opt_arg(args, "module")?;
        let (scope, capability) = match (id.as_str(), module) {
            ("default", _) => (Scope::Default, Capability::Llm),
            (_, Some(module)) => {
                let capability = Capability::parse(&id)?;
                (Scope::Module(module, capability), capability)
            }
            _ => {
                let capability = Capability::parse(&id)?;
                (Scope::Global(capability), capability)
            }
        };
        let text = |name: &str| -> AppResult<Option<String>> {
            Ok(opt_arg::<String>(args, name)?.map(|value| value.trim().to_string()).filter(|value| !value.is_empty()))
        };
        Ok(Self { scope, capability, mode: text("mode")?, base_url: text("baseUrl")?, model: text("model")?, typed_key: text("key")? })
    }

    /// Le service à appeler pour ces valeurs ; `Ok(None)` : rien à appeler (cet ordinateur, pas de service).
    fn remote(&self, state: &AppState) -> AppResult<Option<RemoteProvider>> {
        let stored = read_stored(state, &self.scope)?;
        let mode = match self.mode.as_deref() {
            Some("default") => "auto".to_string(),
            Some(mode) => mode.to_string(),
            // Une adresse saisie sans mode : on essaie cette adresse.
            None if self.base_url.is_some() => "remote".to_string(),
            None => stored.mode().to_string(),
        };
        let with = |scope: &Scope, saved: Option<&StoredRemote>, model: Option<String>| -> AppResult<Option<RemoteProvider>> {
            let base = self.base_url.clone().or_else(|| saved.map(|remote| remote.base_url.clone())).unwrap_or_default();
            if base.trim().is_empty() {
                return Ok(None);
            }
            let base_url = normalize_base_url(&base).map_err(AppError::new)?;
            let api_key = match self.typed_key.clone() {
                Some(key) => Some(key),
                None if saved.is_some_and(|remote| remote.shared_key) => host_key(&base_url)?,
                None => key_for(scope, &base_url)?.or(key_for(&Scope::Default, &base_url)?),
            };
            let voice = saved.map(|remote| remote.voice.clone()).unwrap_or_default();
            Ok(Some(RemoteProvider { base_url, model: model.unwrap_or_default(), api_key, voice }))
        };
        match (&self.scope, mode.as_str()) {
            (_, "local" | "here") => Ok(None),
            (_, "managed") => managed(state, self.capability),
            (_, "remote") => {
                let model = self.model.clone().or_else(|| stored.remote.as_ref().map(|remote| remote.model.clone()));
                with(&self.scope, stored.remote.as_ref(), model)
            }
            (Scope::Default, _) => managed(state, self.capability),
            (Scope::Global(capability), _) => {
                let default = read_stored(state, &Scope::Default)?;
                match default.mode() {
                    "remote" => {
                        let model = self.model.clone().or_else(|| Some(stored.default_model.clone()));
                        with(&Scope::Default, default.remote.as_ref(), model)
                    }
                    "local" | "here" => Ok(None),
                    _ => managed(state, *capability),
                }
            }
            (Scope::Module(module, capability), "publisher") => Ok(need_of(state, module, *capability).as_ref().and_then(publisher)),
            (Scope::Module(module, capability), _) => {
                Ok(decide_for_module(state, module, *capability)?.0.and_then(|provider| provider.remote().cloned()))
            }
        }
    }
}

/// Essaie un service : la liste des modèles (`GET /models`), sinon un petit appel de la capacité. Les valeurs de
/// l’écran sont essayées telles quelles (avant même d’être enregistrées) ; sans clé saisie, la clé enregistrée
/// (celle du choix, sinon celle de l’hôte) sert.
async fn test_provider(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let probe = Probe::read(args)?;
    let capability = probe.capability;
    let worker = state.clone();
    let remote = crate::vault::blocking(move || probe.remote(&worker)).await?;
    let Some(remote) = remote else {
        return Ok(json!({ "ok": false, "message": crate::i18n::tr(&format!("Rien à essayer en ligne pour « {} » : il tourne sur cet ordinateur, ou aucune API n’est indiquée.", capability.label())) }));
    };
    Ok(match test(&remote, capability).await {
        Ok(message) => json!({ "ok": true, "message": crate::i18n::translate(&message) }),
        Err(error) => json!({ "ok": false, "message": crate::i18n::translate(&error.message) }),
    })
}

/// Mots qui désignent, dans le nom d’un modèle, ce qu’il sait faire.
fn model_matches(capability: Capability, id: &str) -> bool {
    let id = id.to_lowercase();
    let any = |words: &[&str]| words.iter().any(|word| id.contains(word));
    let not_chat = ["embed", "whisper", "transcri", "tts", "speech", "moderation", "dall-e", "image-gen", "rerank"];
    match capability {
        Capability::Embeddings => any(&["embed", "bge", "e5-", "gte-", "nomic"]),
        Capability::Transcription => any(&["whisper", "transcri", "stt", "asr", "voxtral"]),
        Capability::Diarization => any(&["diari", "pyannote", "transcri"]),
        Capability::Speech => any(&["tts", "speech", "voice"]),
        Capability::Vision | Capability::Ocr => any(&["vision", "-vl", "vl-", "ocr", "pixtral", "llava", "gpt-4o", "gpt-4.1", "gpt-5", "gemini", "claude"]),
        Capability::Llm | Capability::Decisions => !any(&not_chat),
    }
}

/// Les modèles d’un service, triés, ceux de la fonctionnalité d’abord retenus. `filtered` faux : le nom ne permet
/// pas de les distinguer, tous sont rendus.
fn filter_models(capability: Option<Capability>, mut ids: Vec<String>) -> (Vec<String>, bool) {
    ids.sort();
    ids.dedup();
    let Some(capability) = capability else { return (ids, false) };
    let kept: Vec<String> = ids.iter().filter(|id| model_matches(capability, id)).cloned().collect();
    if kept.is_empty() { (ids, false) } else { (kept, true) }
}

/// Liste les modèles d’un service (`GET {adresse}/models`), pour choisir le modèle d’une fonctionnalité : l’adresse
/// et la clé saisies, sinon celles enregistrées (la clé n’est jamais rendue). Un service sans liste, ou qui refuse,
/// le dit : l’écran passe alors à la saisie du nom.
async fn list_models(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let probe = Probe::read(args)?;
    let capability = (!matches!(probe.scope, Scope::Default)).then_some(probe.capability);
    let worker = state.clone();
    let remote = crate::vault::blocking(move || probe.remote(&worker)).await?;
    let Some(remote) = remote else {
        return Ok(json!({ "ok": false, "reason": "failed", "models": [], "message": crate::i18n::tr("Indiquez l’adresse de l’API pour voir ses modèles.") }));
    };
    let listed = async {
        let request = request(&remote, reqwest::Method::GET, "models", TEST_TIMEOUT)?;
        send_json(&remote, request, crate::i18n::fr("la liste des modèles")).await
    }
    .await;
    Ok(match listed {
        Ok(value) => {
            let ids: Vec<String> = value["data"].as_array().into_iter().flatten().filter_map(|model| model["id"].as_str().map(str::to_string)).collect();
            if ids.is_empty() {
                json!({ "ok": false, "reason": "unlisted", "models": [], "message": crate::i18n::tr(&format!("{} ne donne pas la liste de ses modèles : saisissez le nom du modèle.", remote.host())) })
            } else {
                let (models, filtered) = filter_models(capability, ids);
                json!({ "ok": true, "models": models, "filtered": filtered })
            }
        }
        // Pas de liste (404) : l’écran passe à la saisie du nom ; un refus ou un service muet : à corriger d’abord.
        Err(error) if error.message.contains("(404)") => json!({
            "ok": false,
            "reason": "unlisted",
            "models": [],
            "message": crate::i18n::tr(&format!("{} ne donne pas la liste de ses modèles : saisissez le nom du modèle.", remote.host())),
        }),
        Err(error) => json!({ "ok": false, "reason": "failed", "models": [], "message": crate::i18n::translate(&error.message) }),
    })
}

fn translated(mut value: Value) -> Value {
    crate::i18n::translate_fields(&mut value, &["label", "service", "name", "problems", "warnings", "message"]);
    value
}

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    match command {
        // Noms des fonctionnalités et du service d’Alfred, avertissements : écrits en français, montrés dans la langue
        // de l’utilisateur.
        "ai.providers" => Some(providers(state).await.map(translated)),
        "ai.setProvider" => Some(set_provider(state, args).await.map(translated)),
        "ai.setModuleProvider" => Some(set_module_provider(state, args).await.map(translated)),
        "ai.moduleProviders" => Some(module_providers(state).await.map(translated)),
        "ai.testProvider" => Some(test_provider(state, args).await),
        "ai.listModels" => Some(list_models(state, args).await),
        _ => crate::ai_local::handle(state, command, args).await,
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Client HTTP
// ---------------------------------------------------------------------------------------------------------------

/// Délais : un service lent ne bloque jamais Alfred au-delà.
fn limit(normal: Duration) -> Duration {
    if cfg!(test) {
        Duration::from_secs(2)
    } else {
        normal
    }
}

/// Délai de connexion : 10 s, ou 1 s pendant les tests, toujours sous `limit` de la requête la plus courte.
fn connect_limit() -> Duration {
    if cfg!(test) {
        Duration::from_secs(1)
    } else {
        Duration::from_secs(10)
    }
}

const TEST_TIMEOUT: Duration = Duration::from_secs(15);
const EMBED_TIMEOUT: Duration = Duration::from_secs(60);
const AUDIO_TIMEOUT: Duration = Duration::from_secs(180);
const CHAT_TIMEOUT: Duration = Duration::from_secs(120);
const SPEECH_TIMEOUT: Duration = Duration::from_secs(60);

/// Client partagé : connexions gardées ouvertes, pas de redirection (la clé ne suit jamais vers un autre hôte).
fn http() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(format!("alfred/{}", env!("CARGO_PKG_VERSION")))
            .redirect(reqwest::redirect::Policy::none())
            // Le délai de connexion reste plus court que celui de toute requête : une connexion qui n’aboutit pas
            // (sous Windows, un port fermé n’est refusé qu’après plusieurs essais, vers 2 s) finit en échec de
            // connexion, « injoignable », et non en délai de requête dépassé, « ne répond pas ».
            .connect_timeout(connect_limit())
            .build()
            .unwrap_or_default()
    })
}

fn request(remote: &RemoteProvider, method: reqwest::Method, path: &str, timeout: Duration) -> AppResult<reqwest::RequestBuilder> {
    let mut request = http().request(method, remote.url(path)).timeout(limit(timeout));
    if let Some(key) = &remote.api_key {
        let value = reqwest::header::HeaderValue::from_str(&format!("Bearer {key}"))
            .map_err(|_| AppError::new("La clé API contient des caractères interdits."))?;
        request = request.header(reqwest::header::AUTHORIZATION, value);
    }
    Ok(request)
}

/// Retire la clé d’un texte venu du service, et le raccourcit.
fn scrub(text: &str, remote: &RemoteProvider) -> String {
    let mut text = text.trim().to_string();
    if let Some(key) = remote.api_key.as_deref().filter(|key| key.len() >= 4) {
        text = text.replace(key, "•••");
    }
    if text.chars().count() > 300 {
        text = format!("{}…", text.chars().take(300).collect::<String>());
    }
    text
}

/// Le message d’erreur d’un service compatible OpenAI (`{"error": {"message": …}}`), nettoyé.
fn service_message(body: &str, remote: &RemoteProvider) -> Option<String> {
    let value: Value = serde_json::from_str(body).ok()?;
    let message = value["error"]["message"].as_str().or_else(|| value["error"].as_str()).or_else(|| value["detail"].as_str())?;
    Some(scrub(message, remote)).filter(|message| !message.is_empty())
}

fn status_failure(status: reqwest::StatusCode, body: &str, remote: &RemoteProvider, what: &str) -> AppError {
    let host = remote.host();
    let said = service_message(body, remote).map(|message| crate::i18n::fr(format!(" Le service dit : « {message} »"))).unwrap_or_default();
    AppError::new(match status.as_u16() {
        401 | 403 => format!("{host} refuse l’accès ({status}) : clé API manquante ou refusée. Vérifiez la clé dans Réglages › Modèles.{said}"),
        404 => format!("{host} ne connaît pas {what} (404) : vérifiez l’adresse (avec ou sans /v1) et le nom du modèle « {} ».{said}", remote.model),
        429 => format!("{host} limite les appels (429) : trop de demandes ou quota épuisé. Réessayez plus tard.{said}"),
        300..=399 => format!("{host} redirige {what} ({status}) : indiquez l’adresse finale du service."),
        _ => format!("{host} a répondu {status} pour {what}.{said}"),
    })
}

fn send_failure(failure: &reqwest::Error, remote: &RemoteProvider, what: &str) -> AppError {
    let host = remote.host();
    if crate::model_files::certificate_refused(failure) {
        return AppError::new(crate::model_files::certificate_failure(&host));
    }
    // Une connexion qui n’aboutit pas (refusée, ou sans réponse dans le délai) : le service est injoignable. Sous
    // Windows, un port fermé n’est refusé qu’après plusieurs essais, au-delà du délai de connexion.
    if failure.is_timeout() && !failure.is_connect() {
        return AppError::new(format!("{host} ne répond pas pour {what} (délai dépassé)."));
    }
    if failure.is_decode() || failure.is_body() {
        return AppError::new(format!("{host} a interrompu ou mal formé sa réponse pour {what}."));
    }
    AppError::new(format!("{host} est injoignable. Vérifiez l’adresse du service et la connexion au réseau."))
}

/// Envoie et rend le corps d’une réponse réussie ; une erreur claire, en français, sinon.
async fn send(remote: &RemoteProvider, request: reqwest::RequestBuilder, what: &str) -> AppResult<(reqwest::header::HeaderMap, Vec<u8>)> {
    let response = request.send().await.map_err(|failure| send_failure(&failure, remote, what))?;
    let status = response.status();
    let headers = response.headers().clone();
    let body = response.bytes().await.map_err(|failure| send_failure(&failure, remote, what))?;
    if !status.is_success() {
        return Err(status_failure(status, &String::from_utf8_lossy(&body), remote, what));
    }
    Ok((headers, body.to_vec()))
}

async fn send_json(remote: &RemoteProvider, request: reqwest::RequestBuilder, what: &str) -> AppResult<Value> {
    let (_, body) = send(remote, request, what).await?;
    serde_json::from_slice(&body).map_err(|_| AppError::new(format!("{} a répondu pour {what} dans un format inattendu (JSON attendu).", remote.host())))
}

/// Exécute un futur de ce client depuis du code synchrone : un fil bloquant du moteur (`spawn_blocking`), ou un fil
/// à soi sans moteur. Jamais depuis un fil asynchrone.
pub fn block_on<F: std::future::Future>(future: F) -> F::Output {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => handle.block_on(future),
        Err(_) => tokio::runtime::Builder::new_current_thread().enable_all().build().expect("moteur asynchrone").block_on(future),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Appels
// ---------------------------------------------------------------------------------------------------------------

/// Essaie le service et rend un message de réussite. `GET /models` d’abord ; un service qui ne l’a pas (404) est
/// essayé par un petit appel de la capacité.
pub async fn test(remote: &RemoteProvider, capability: Capability) -> AppResult<String> {
    if remote.model.is_empty() {
        return Err(AppError::new("Indiquez le nom du modèle du service."));
    }
    let host = remote.host();
    let listed = send_json(remote, request(remote, reqwest::Method::GET, "models", TEST_TIMEOUT)?, crate::i18n::fr("la liste des modèles")).await;
    match listed {
        Ok(value) => {
            let ids: Vec<&str> = value["data"].as_array().into_iter().flatten().filter_map(|model| model["id"].as_str()).collect();
            if ids.is_empty() || ids.contains(&remote.model.as_str()) {
                Ok(crate::i18n::fr(format!("{host} répond : le modèle « {} » est prêt.", remote.model)))
            } else {
                Err(AppError::new(format!("{host} répond, mais ne propose pas le modèle « {} ». Vérifiez son nom.", remote.model)))
            }
        }
        Err(error) if error.message.contains("(404)") => {
            match capability {
                Capability::Embeddings => embed(remote, &["essai".to_string()]).await.map(|_| ())?,
                Capability::Llm | Capability::Vision | Capability::Ocr | Capability::Decisions => {
                    chat(remote, &[ChatMessage::user("Réponds seulement : ok")], ChatOptions { max_tokens: Some(5), json: false }).await.map(|_| ())?
                }
                Capability::Speech => speak(remote, "Bonjour").await.map(|_| ())?,
                Capability::Transcription | Capability::Diarization => {
                    transcribe(remote, wav_bytes(&vec![0.0; 16_000], 16_000), None).await.map(|_| ())?
                }
            }
            Ok(crate::i18n::fr(format!("{host} répond : le modèle « {} » a fonctionné.", remote.model)))
        }
        Err(error) => Err(error),
    }
}

/// Vecteurs normalisés de `texts`, dans leur ordre (`POST /embeddings`).
pub async fn embed(remote: &RemoteProvider, texts: &[String]) -> AppResult<Vec<Vec<f32>>> {
    if texts.is_empty() {
        return Ok(Vec::new());
    }
    let body = json!({ "model": remote.model, "input": texts, "encoding_format": "float" });
    let value = send_json(remote, request(remote, reqwest::Method::POST, "embeddings", EMBED_TIMEOUT)?.json(&body), crate::i18n::fr("les vecteurs")).await?;
    let mut rows: Vec<(usize, Vec<f32>)> = value["data"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(position, item)| {
            let index = item["index"].as_u64().map(|index| index as usize).unwrap_or(position);
            let vector: Vec<f32> = serde_json::from_value(item["embedding"].clone()).ok()?;
            Some((index, vector))
        })
        .collect();
    rows.sort_by_key(|(index, _)| *index);
    if rows.len() != texts.len() {
        return Err(AppError::new(format!("{} a rendu {} vecteurs pour {} textes.", remote.host(), rows.len(), texts.len())));
    }
    Ok(rows.into_iter().map(|(_, vector)| normalized(vector)).collect())
}

fn normalized(mut vector: Vec<f32>) -> Vec<f32> {
    let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
    if norm > 0.0 {
        vector.iter_mut().for_each(|value| *value /= norm);
    }
    vector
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

fn segments_of(value: &Value) -> Vec<Segment> {
    value["segments"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|segment| Segment {
            start: segment["start"].as_f64().unwrap_or(0.0),
            end: segment["end"].as_f64().unwrap_or(0.0),
            text: segment["text"].as_str().unwrap_or_default().trim().to_string(),
            speaker: match &segment["speaker"] {
                Value::String(name) => Some(name.clone()),
                Value::Number(number) => Some(format!("SPEAKER_{number}")),
                _ => None,
            },
        })
        .collect()
}

fn transcript_of(value: &Value) -> Transcript {
    let segments = segments_of(value);
    let text = value["text"].as_str().map(str::to_string).unwrap_or_else(|| {
        segments.iter().map(|segment| segment.text.as_str()).collect::<Vec<_>>().join(" ")
    });
    Transcript { text: text.trim().to_string(), segments }
}

fn audio_form(remote: &RemoteProvider, wav: &[u8], format: &str, language: Option<&str>) -> AppResult<reqwest::multipart::Form> {
    let file = reqwest::multipart::Part::bytes(wav.to_vec())
        .file_name("audio.wav")
        .mime_str("audio/wav")
        .map_err(|_| AppError::new("Audio mal formé."))?;
    let mut form = reqwest::multipart::Form::new()
        .part("file", file)
        .text("model", remote.model.clone())
        .text("response_format", format.to_string());
    if format == "verbose_json" {
        form = form.text("timestamp_granularities[]", "segment");
    }
    if format == "diarized_json" {
        form = form.text("chunking_strategy", "auto");
    }
    if let Some(language) = language.filter(|language| !language.is_empty()) {
        form = form.text("language", language.to_string());
    }
    Ok(form)
}

/// Texte et passages d’un enregistrement WAV (`POST /audio/transcriptions`, `verbose_json`). Un service qui ne
/// connaît pas `verbose_json` (400) est rappelé en `json` : le texte seul, en un passage.
pub async fn transcribe(remote: &RemoteProvider, wav: Vec<u8>, language: Option<&str>) -> AppResult<Transcript> {
    let what = crate::i18n::fr("la transcription");
    let first = request(remote, reqwest::Method::POST, "audio/transcriptions", AUDIO_TIMEOUT)?
        .multipart(audio_form(remote, &wav, "verbose_json", language)?);
    let value = match send_json(remote, first, what).await {
        Ok(value) => value,
        Err(error) if error.message.contains(" 400 ") => {
            let again = request(remote, reqwest::Method::POST, "audio/transcriptions", AUDIO_TIMEOUT)?
                .multipart(audio_form(remote, &wav, "json", language)?);
            send_json(remote, again, what).await?
        }
        Err(error) => return Err(error),
    };
    Ok(transcript_of(&value))
}

/// Qui parle quand : les passages et leur locuteur (`POST /audio/transcriptions`, `diarized_json`). Accepte toute
/// réponse avec `segments[].speaker` : le format d’OpenAI (`gpt-4o-transcribe-diarize`) comme un petit serveur maison
/// (pyannote derrière une route compatible). Un passage sans locuteur est écarté.
pub async fn diarize(remote: &RemoteProvider, wav: Vec<u8>, language: Option<&str>) -> AppResult<Vec<Segment>> {
    let form = audio_form(remote, &wav, "diarized_json", language)?;
    let value = send_json(remote, request(remote, reqwest::Method::POST, "audio/transcriptions", AUDIO_TIMEOUT)?.multipart(form), crate::i18n::fr("la reconnaissance des locuteurs")).await?;
    let segments: Vec<Segment> = segments_of(&value).into_iter().filter(|segment| segment.speaker.is_some()).collect();
    if segments.is_empty() {
        return Err(AppError::new(format!(
            "{} n’a pas rendu de locuteurs : le modèle « {} » ne reconnaît pas qui parle.",
            remote.host(),
            remote.model
        )));
    }
    Ok(segments)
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

/// Fréquence du PCM brut que renvoie l’API d’OpenAI (`response_format: "pcm"`).
const PCM_RATE: u32 = 24_000;

/// Prononce `text` (`POST /audio/speech`) et rend l’audio. Demande du PCM brut 24 kHz ; un service qui rend un WAV
/// est lu aussi.
pub async fn speak(remote: &RemoteProvider, text: &str) -> AppResult<Audio> {
    let voice = if remote.voice.is_empty() { "alloy" } else { remote.voice.as_str() };
    let body = json!({ "model": remote.model, "input": text, "voice": voice, "response_format": "pcm" });
    let (headers, bytes) = send(remote, request(remote, reqwest::Method::POST, "audio/speech", SPEECH_TIMEOUT)?.json(&body), crate::i18n::fr("la voix")).await?;
    let wav = bytes.starts_with(b"RIFF")
        || headers.get(reqwest::header::CONTENT_TYPE).and_then(|value| value.to_str().ok()).is_some_and(|kind| kind.contains("wav"));
    if wav {
        return parse_wav(&bytes).ok_or_else(|| AppError::new(format!("{} a rendu un WAV illisible (PCM 16 bits attendu).", remote.host())));
    }
    Ok(Audio { sample_rate: PCM_RATE, samples: pcm16(&bytes, 1) })
}

fn pcm16(bytes: &[u8], channels: usize) -> Vec<f32> {
    let channels = channels.max(1);
    bytes
        .chunks_exact(2 * channels)
        .map(|frame| frame.as_chunks::<2>().0.iter().map(|pair| f32::from(i16::from_le_bytes(*pair)) / 32_768.0).sum::<f32>() / channels as f32)
        .collect()
}

/// Taux d’échantillonnage qu’un son peut avoir. Hors de là, l’en-tête est faux : rééchantillonner demanderait une
/// mémoire démesurée.
const WAV_RATES: std::ops::RangeInclusive<u32> = 8_000..=192_000;

/// Un WAV PCM 16 bits, ramené en mono.
fn parse_wav(bytes: &[u8]) -> Option<Audio> {
    if !bytes.starts_with(b"RIFF") || bytes.get(8..12)? != b"WAVE" {
        return None;
    }
    let (mut position, mut format) = (12, None);
    while position + 8 <= bytes.len() {
        let id = &bytes[position..position + 4];
        let size = u32::from_le_bytes(bytes[position + 4..position + 8].try_into().ok()?) as usize;
        let body = position + 8;
        if id == b"fmt " {
            let channels = u16::from_le_bytes(bytes.get(body + 2..body + 4)?.try_into().ok()?) as usize;
            let rate = u32::from_le_bytes(bytes.get(body + 4..body + 8)?.try_into().ok()?);
            let bits = u16::from_le_bytes(bytes.get(body + 14..body + 16)?.try_into().ok()?);
            format = Some((channels, rate, bits));
        } else if id == b"data" {
            let (channels, rate, bits) = format?;
            if bits != 16 || !WAV_RATES.contains(&rate) {
                return None;
            }
            // Un flux en continu annonce parfois une taille de données fausse : on prend ce qui est là.
            let end = body.saturating_add(size).min(bytes.len());
            return Some(Audio { sample_rate: rate, samples: pcm16(&bytes[body..end], channels) });
        }
        position = body + size + (size & 1);
    }
    None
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

impl ChatMessage {
    pub fn system(text: impl Into<String>) -> Self {
        Self { role: "system".into(), parts: vec![Part::Text(text.into())] }
    }

    pub fn user(text: impl Into<String>) -> Self {
        Self { role: "user".into(), parts: vec![Part::Text(text.into())] }
    }

    /// Une question sur une image (PNG, JPEG, WebP…).
    pub fn user_with_image(text: impl Into<String>, mime: impl Into<String>, bytes: Vec<u8>) -> Self {
        Self { role: "user".into(), parts: vec![Part::Text(text.into()), Part::Image { mime: mime.into(), bytes }] }
    }

    fn to_json(&self) -> Value {
        // Un message de texte seul reste une chaîne : certains serveurs n’acceptent pas les listes de parties.
        if let [Part::Text(text)] = self.parts.as_slice() {
            return json!({ "role": self.role, "content": text });
        }
        let parts: Vec<Value> = self
            .parts
            .iter()
            .map(|part| match part {
                Part::Text(text) => json!({ "type": "text", "text": text }),
                Part::Image { mime, bytes } => json!({
                    "type": "image_url",
                    "image_url": { "url": format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)) },
                }),
            })
            .collect();
        json!({ "role": self.role, "content": parts })
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ChatOptions {
    pub max_tokens: Option<u32>,
    /// Réponse en objet JSON (`response_format: json_object`).
    pub json: bool,
}

/// La réponse du modèle (`POST /chat/completions`), en texte.
pub async fn chat(remote: &RemoteProvider, messages: &[ChatMessage], options: ChatOptions) -> AppResult<String> {
    let mut body = json!({
        "model": remote.model,
        "messages": messages.iter().map(ChatMessage::to_json).collect::<Vec<_>>(),
        "temperature": 0,
    });
    if let Some(max) = options.max_tokens {
        body["max_tokens"] = json!(max);
    }
    if options.json {
        body["response_format"] = json!({ "type": "json_object" });
    }
    let value = send_json(remote, request(remote, reqwest::Method::POST, "chat/completions", CHAT_TIMEOUT)?.json(&body), crate::i18n::fr("la réponse")).await?;
    let content = &value["choices"][0]["message"]["content"];
    match content {
        Value::String(text) => Ok(text.clone()),
        Value::Array(parts) => Ok(parts.iter().filter_map(|part| part["text"].as_str()).collect::<Vec<_>>().join("")),
        _ => Err(AppError::new(format!("{} a répondu sans texte.", remote.host()))),
    }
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
// Tests
// ---------------------------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::{get, post};

    /// Les clés des fonctionnalités (`ai-provider-…`) sont communes à tout le trousseau des tests : ceux qui en écrivent
    /// passent un par un.
    pub(super) static KEYS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    use axum::Router;

    async fn serve(router: Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        format!("http://{address}")
    }

    fn remote(base: &str, key: Option<&str>) -> RemoteProvider {
        RemoteProvider {
            base_url: normalize_base_url(base).unwrap(),
            model: "modele".into(),
            api_key: key.map(str::to_string),
            voice: String::new(),
        }
    }

    /// Un serveur qui accepte la connexion et ne répond jamais.
    async fn silent() -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let mut kept = Vec::new();
            while let Ok((socket, _)) = listener.accept().await {
                kept.push(socket);
            }
        });
        format!("http://{address}")
    }

    #[test]
    fn addresses_take_or_leave_v1_and_drop_pasted_paths() {
        assert_eq!(normalize_base_url("https://api.openai.com").unwrap(), "https://api.openai.com/v1");
        assert_eq!(normalize_base_url("https://api.openai.com/v1/").unwrap(), "https://api.openai.com/v1");
        assert_eq!(normalize_base_url("https://openrouter.ai/api/v1").unwrap(), "https://openrouter.ai/api/v1");
        assert_eq!(normalize_base_url("http://localhost:8000/v1/chat/completions").unwrap(), "http://localhost:8000/v1");
        assert_eq!(normalize_base_url("http://localhost:8000/v1/embeddings").unwrap(), "http://localhost:8000/v1");
        assert!(normalize_base_url("ftp://x").is_err());
        assert!(normalize_base_url("https://user:secret@host").unwrap_err().contains("clé"));
    }

    #[test]
    fn the_key_never_shows_in_debug() {
        let shown = format!("{:?}", remote("https://h", Some("sk-tres-secret")));
        assert!(!shown.contains("sk-tres-secret"), "{shown}");
    }

    #[tokio::test]
    async fn embeddings_come_back_normalized_and_in_order_with_the_key_sent() {
        let router = Router::new().route(
            "/v1/embeddings",
            post(|headers: axum::http::HeaderMap, axum::Json(body): axum::Json<Value>| async move {
                assert_eq!(headers["authorization"], "Bearer sk-test");
                assert_eq!(body["model"], "modele");
                axum::Json(json!({ "data": [
                    { "index": 1, "embedding": [0.0, 2.0] },
                    { "index": 0, "embedding": [3.0, 4.0] },
                ]}))
            }),
        );
        let base = serve(router).await;
        let vectors = embed(&remote(&base, Some("sk-test")), &["a".into(), "b".into()]).await.unwrap();
        assert_eq!(vectors, vec![vec![0.6, 0.8], vec![0.0, 1.0]]);
    }

    #[tokio::test]
    async fn a_refused_key_is_explained_without_the_key() {
        let router = Router::new().route(
            "/v1/embeddings",
            post(|| async {
                (
                    axum::http::StatusCode::UNAUTHORIZED,
                    axum::Json(json!({ "error": { "message": "Incorrect API key provided: sk-mauvaise-cle" } })),
                )
            }),
        );
        let base = serve(router).await;
        let error = embed(&remote(&base, Some("sk-mauvaise-cle")), &["a".into()]).await.unwrap_err();
        assert!(error.message.contains("refuse l’accès (401"), "{}", error.message);
        assert!(!error.message.contains("sk-mauvaise-cle"), "{}", error.message);
    }

    #[tokio::test]
    async fn a_service_that_never_answers_times_out() {
        let base = silent().await;
        let started = std::time::Instant::now();
        let error = embed(&remote(&base, None), &["a".into()]).await.unwrap_err();
        assert!(error.message.contains("ne répond pas"), "{}", error.message);
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[tokio::test]
    async fn an_unreachable_service_says_so() {
        // Un port fermé : la connexion est refusée tout de suite.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        let error = embed(&remote(&format!("http://{address}"), None), &["a".into()]).await.unwrap_err();
        assert!(error.message.contains("injoignable"), "{}", error.message);
    }

    #[tokio::test]
    async fn transcriptions_and_speakers_are_read_from_segments() {
        let router = Router::new().route(
            "/v1/audio/transcriptions",
            post(|body: axum::body::Bytes| async move {
                let text = String::from_utf8_lossy(&body);
                if text.contains("diarized_json") {
                    axum::Json(json!({ "text": "Bonjour. Salut.", "segments": [
                        { "start": 0.0, "end": 1.0, "text": "Bonjour.", "speaker": "A" },
                        { "start": 1.0, "end": 2.0, "text": "Salut.", "speaker": 1 },
                    ]}))
                } else {
                    assert!(text.contains("verbose_json"));
                    assert!(text.contains("RIFF"));
                    axum::Json(json!({ "text": " Bonjour. ", "segments": [{ "start": 0.0, "end": 1.5, "text": " Bonjour." }] }))
                }
            }),
        );
        let base = serve(router).await;
        let remote = remote(&base, None);
        let wav = wav_bytes(&[0.0; 1_600], 16_000);
        let transcript = transcribe(&remote, wav.clone(), Some("fr")).await.unwrap();
        assert_eq!(transcript.text, "Bonjour.");
        assert_eq!(transcript.segments[0].end, 1.5);
        let turns = diarize(&remote, wav, None).await.unwrap();
        assert_eq!(turns.iter().map(|turn| turn.speaker.clone().unwrap()).collect::<Vec<_>>(), ["A", "SPEAKER_1"]);
    }

    #[tokio::test]
    async fn chat_sends_images_as_data_uris_and_reads_the_answer() {
        let router = Router::new().route(
            "/v1/chat/completions",
            post(|axum::Json(body): axum::Json<Value>| async move {
                let url = body["messages"][0]["content"][1]["image_url"]["url"].as_str().unwrap().to_string();
                assert!(url.starts_with("data:image/png;base64,"), "{url}");
                assert_eq!(body["response_format"]["type"], "json_object");
                axum::Json(json!({ "choices": [{ "message": { "content": "```json\n{\"ok\": true}\n```" } }] }))
            }),
        );
        let base = serve(router).await;
        let message = ChatMessage::user_with_image("Que vois-tu ?", "image/png", vec![1, 2, 3]);
        let answer = chat(&remote(&base, None), &[message], ChatOptions { json: true, ..Default::default() }).await.unwrap();
        assert_eq!(json_in(&answer).unwrap()["ok"], true);
    }

    #[tokio::test]
    async fn speech_reads_raw_pcm_and_wav() {
        let router = Router::new()
            .route("/v1/audio/speech", post(|| async { vec![0u8, 64, 0, 192] }))
            .route(
                "/wav/v1/audio/speech",
                post(|| async { ([(axum::http::header::CONTENT_TYPE, "audio/wav")], wav_bytes(&[0.5, -0.5], 16_000)) }),
            );
        let base = serve(router).await;
        let pcm = speak(&remote(&base, None), "Bonjour").await.unwrap();
        assert_eq!(pcm, Audio { sample_rate: 24_000, samples: vec![0.5, -0.5] });
        let wav = speak(&remote(&format!("{base}/wav/v1"), None), "Bonjour").await.unwrap();
        assert_eq!(wav.sample_rate, 16_000);
        assert_eq!(wav.samples.len(), 2);
    }

    #[tokio::test]
    async fn the_test_lists_models_and_names_a_missing_one() {
        let router = Router::new().route("/v1/models", get(|| async { axum::Json(json!({ "data": [{ "id": "autre" }] })) }));
        let base = serve(router).await;
        let error = test(&remote(&base, None), Capability::Llm).await.unwrap_err();
        assert!(error.message.contains("ne propose pas le modèle « modele »"), "{}", error.message);
    }

    #[tokio::test]
    async fn settings_round_trip_without_ever_returning_the_key() {
        let _keys = KEYS.lock().await;
        let (state, _dir) = crate::clients::testing::test_state();
        let router = Router::new().route("/v1/models", get(|| async { axum::Json(json!({ "data": [{ "id": "vision-1" }] })) }));
        let base = serve(router).await;
        let invoke = |command: &'static str, args: Value| crate::clients::testing::invoke(&state, command, args);

        assert_eq!(resolve(&state, Capability::Vision).await.unwrap(), Provider::Local);
        let saved = invoke("ai.setProvider", json!({
            "capability": "vision", "mode": "remote", "key": "sk-vision",
            "remote": { "baseUrl": base, "model": "vision-1" },
        }))
        .await
        .unwrap();
        assert_eq!(saved["hasKey"], true);
        assert!(!saved.to_string().contains("sk-vision"));
        let Provider::Remote(remote) = resolve(&state, Capability::Vision).await.unwrap() else { panic!("distant attendu") };
        assert_eq!(remote.base_url, format!("{base}/v1"));
        assert_eq!(remote.api_key.as_deref(), Some("sk-vision"));
        assert_eq!(remote.id(), format!("remote:{}/vision-1", remote.host()));

        let all = invoke("ai.providers", Value::Null).await.unwrap();
        assert!(!all.to_string().contains("sk-vision"));
        let tested = invoke("ai.testProvider", json!({ "capability": "vision" })).await.unwrap();
        assert_eq!(tested["ok"], true, "{tested}");

        // Clé absente : inchangée ; retour au local : le fournisseur suit.
        invoke("ai.setProvider", json!({ "capability": "vision", "mode": "local" })).await.unwrap();
        assert_eq!(resolve(&state, Capability::Vision).await.unwrap(), Provider::Local);
        let back = invoke("ai.setProvider", json!({ "capability": "vision", "mode": "remote", "remote": { "baseUrl": base, "model": "vision-1" } }))
            .await
            .unwrap();
        assert_eq!(back["hasKey"], true);
        // Clé vide : effacée.
        let cleared = invoke("ai.setProvider", json!({ "capability": "vision", "mode": "remote", "key": "", "remote": { "baseUrl": base, "model": "vision-1" } }))
            .await
            .unwrap();
        assert_eq!(cleared["hasKey"], false);
    }

    #[tokio::test]
    async fn testing_a_service_that_never_answers_reports_it() {
        let (state, _dir) = crate::clients::testing::test_state();
        let base = silent().await;
        let tested = crate::clients::testing::invoke(&state, "ai.testProvider", json!({ "capability": "llm", "baseUrl": base, "model": "m" }))
            .await
            .unwrap();
        assert_eq!(tested["ok"], false);
        assert!(tested["message"].as_str().unwrap().contains("ne répond pas"), "{tested}");
    }

    fn module_with(id: &str, need: crate::space::AiNeed) -> crate::space::ModuleManifest {
        crate::space::ModuleManifest { id: id.into(), name: id.into(), version: "1.0.0".into(), ai: vec![need], ..Default::default() }
    }

    /// Parakeet choisi pour toute la transcription, module Réunions sans choix à lui : sa ligne et son étape
    /// d’installation nomment Parakeet Ultra (le réglage général), jamais un Whisper.
    #[test]
    fn a_module_without_its_own_choice_shows_the_general_local_model() {
        let (state, _dir) = crate::clients::testing::test_state();
        let mut config = crate::voice::load_config(&state).unwrap();
        config.whisper_level = Some("parakeet-ultra".into());
        crate::voice::save_config(&state, &config).unwrap();
        let module = module_with("reunions", crate::space::AiNeed { capability: "transcription".into(), local_model: Some("large-v3-turbo".into()), ..Default::default() });
        let step = &module_steps(&state, &module)[0];
        assert_eq!(step["general"]["provider"], "local", "{step}");
        assert_eq!(step["general"]["model"], "Parakeet Ultra", "{step}");
        if step["provider"] == "local" {
            assert_eq!(step["model"], "Parakeet Ultra", "{step}");
        }
        assert!(!step.to_string().contains("Whisper"), "{step}");
    }

    #[tokio::test]
    async fn a_module_resolves_its_choice_then_the_user_then_the_service_then_the_publisher() {
        let (state, _dir) = crate::clients::testing::test_state();
        let module = crate::clients::testing::unique("reunions");
        let space = state.space().unwrap();
        // Une capacité sans modèle local : un modèle local installé sur le poste qui lance les essais (cache Hugging
        // Face partagé) passerait avant le service de l’éditeur.
        let need = crate::space::AiNeed { capability: "llm".into(), ..Default::default() };
        space.write_module(&module_with(&module, need.clone())).unwrap();

        // Rien d’utilisable : l’erreur « à configurer », typée.
        let error = resolve_for_module(&state, Capability::Llm, &module).await.unwrap_err();
        assert_eq!(error.detail.as_ref().unwrap()["code"], "ai-setup");
        let setup = crate::setup::status(&state, Some(&module)).unwrap();
        assert_eq!(setup["modules"][0]["ready"], false);
        assert_eq!(setup["modules"][0]["aiSteps"][0]["state"], "missing");

        // Le service de l’éditeur, en dernier recours.
        let publisher = crate::space::AiDefault { base_url: "https://editeur.example".into(), model: "modele-editeur".into(), auth: "none".into(), key: None };
        space.write_module(&module_with(&module, crate::space::AiNeed { default: Some(publisher), ..need.clone() })).unwrap();
        let Provider::Remote(remote) = resolve_for_module(&state, Capability::Llm, &module).await.unwrap() else { panic!() };
        assert_eq!(remote.base_url, "https://editeur.example/v1");

        // Le service IA d’Alfred passe avant.
        let config = ServiceConfig {
            base_url: "https://ia.entreprise.example".into(),
            key: Some("cle-application".into()),
            models: [("llm".to_string(), "llm-1".to_string())].into(),
            ..Default::default()
        };
        use_service(&state, Some(config));
        let Provider::Managed(managed) = resolve_for_module(&state, Capability::Llm, &module).await.unwrap() else { panic!() };
        assert_eq!((managed.model.as_str(), managed.api_key.as_deref()), ("llm-1", Some("cle-application")));
        assert_eq!(crate::setup::status(&state, Some(&module)).unwrap()["modules"][0]["aiSteps"][0]["via"], "service");

        // Le choix de l’utilisateur pour ce module l’emporte sur tout.
        crate::clients::testing::invoke(&state, "ai.setModuleProvider", json!({
            "module": module, "capability": "llm", "mode": "remote", "key": "sk-a-moi",
            "remote": { "baseUrl": "http://127.0.0.1:9/v1", "model": "le-mien" },
        }))
        .await
        .unwrap();
        let Provider::Remote(mine) = resolve_for_module(&state, Capability::Llm, &module).await.unwrap() else { panic!() };
        assert_eq!((mine.model.as_str(), mine.api_key.as_deref()), ("le-mien", Some("sk-a-moi")));

        // Retour à l’automatique : le service d’Alfred revient.
        crate::clients::testing::invoke(&state, "ai.setModuleProvider", json!({ "module": module, "capability": "llm", "mode": "auto" }))
            .await
            .unwrap();
        assert!(matches!(resolve_for_module(&state, Capability::Llm, &module).await.unwrap(), Provider::Managed(_)));
        use_service(&state, None);
    }

    #[tokio::test]
    async fn the_alfred_service_is_automatic_until_the_user_chooses() {
        let (state, _dir) = crate::clients::testing::test_state();
        assert_eq!(resolve(&state, Capability::Llm).await.unwrap(), Provider::Local);
        let config = ServiceConfig {
            base_url: "https://ia.entreprise.example/v1".into(),
            auth: "none".into(),
            models: [("llm".to_string(), "mistral".to_string())].into(),
            ..Default::default()
        };
        use_service(&state, Some(config));
        assert!(matches!(resolve(&state, Capability::Llm).await.unwrap(), Provider::Managed(_)));
        // Une capacité que le service ne propose pas reste locale.
        assert_eq!(resolve(&state, Capability::Ocr).await.unwrap(), Provider::Local);
        let listed = crate::clients::testing::invoke(&state, "ai.providers", Value::Null).await.unwrap();
        let llm = listed["providers"].as_array().unwrap().iter().find(|item| item["capability"] == "llm").unwrap().clone();
        assert_eq!((llm["mode"].as_str(), llm["effective"].as_str()), (Some("default"), Some("managed")));
        crate::clients::testing::invoke(&state, "ai.setProvider", json!({ "capability": "llm", "mode": "local" })).await.unwrap();
        assert_eq!(resolve(&state, Capability::Llm).await.unwrap(), Provider::Local);
        use_service(&state, None);
    }

    #[test]
    fn the_service_is_read_from_variables_and_never_shows_its_key() {
        let variables: HashMap<&str, &str> = [
            ("ALFRED_AI_SERVICE_URL", "https://ia.example"),
            ("ALFRED_AI_SERVICE_KEY", "cle-secrete"),
            ("ALFRED_AI_SERVICE_MODELS", "transcription=whisper-large-v3, ocr = paddle"),
        ]
        .into();
        let config = ServiceConfig::from_variables(|name| variables.get(name).map(|value| value.to_string())).unwrap();
        assert_eq!(config.model(Capability::Ocr), Some("paddle"));
        assert_eq!(config.model(Capability::Llm), None);
        assert!(!format!("{config:?}").contains("cle-secrete"));
        assert_eq!(config.display_name(), "Service IA d’Alfred");
    }

    fn recommended_api(base_url: &str, auth: &str, key: Option<&str>) -> crate::space::AiRecommended {
        crate::space::AiRecommended { mode: "remote".into(), base_url: base_url.into(), model: "modele-recommande".into(), auth: auth.into(), key: key.map(str::to_string) }
    }

    #[tokio::test]
    async fn a_module_recommendation_beats_the_feature_setting_and_the_user_can_override_it() {
        let (state, _dir) = crate::clients::testing::test_state();
        let module = crate::clients::testing::unique("transcripteur");
        let space = state.space().unwrap();
        let invoke = |command: &'static str, args: Value| crate::clients::testing::invoke(&state, command, args);
        // L’utilisateur a choisi « Local » pour la fonctionnalité.
        invoke("ai.setProvider", json!({ "capability": "llm", "mode": "local" })).await.unwrap();

        // Le module recommande une API, sans clé : elle passe devant le réglage de la fonctionnalité.
        let need = crate::space::AiNeed { capability: "llm".into(), recommended: Some(recommended_api("https://editeur.example", "none", None)), ..Default::default() };
        space.write_module(&module_with(&module, need)).unwrap();
        let Provider::Remote(remote) = resolve_for_module(&state, Capability::Llm, &module).await.unwrap() else { panic!("API recommandée attendue") };
        assert_eq!((remote.base_url.as_str(), remote.model.as_str()), ("https://editeur.example/v1", "modele-recommande"));
        let steps = crate::setup::status(&state, Some(&module)).unwrap();
        assert_eq!(steps["modules"][0]["aiSteps"][0]["via"], "recommended");
        assert_eq!(steps["modules"][0]["aiSteps"][0]["recommended"]["host"], "editeur.example");

        // Forcé en local pour ce module : la recommandation ne sert plus.
        invoke("ai.setModuleProvider", json!({ "module": module, "capability": "llm", "mode": "local" })).await.unwrap();
        assert_eq!(resolve_for_module(&state, Capability::Llm, &module).await.unwrap(), Provider::Local);
        // « Comme le réglage de la fonctionnalité » : la recommandation est sautée, le local de l’utilisateur sert.
        invoke("ai.setModuleProvider", json!({ "module": module, "capability": "llm", "mode": "capability" })).await.unwrap();
        assert_eq!(resolve_for_module(&state, Capability::Llm, &module).await.unwrap(), Provider::Local);
        // Retour à la proposition du module.
        invoke("ai.setModuleProvider", json!({ "module": module, "capability": "llm", "mode": "auto" })).await.unwrap();
        assert!(matches!(resolve_for_module(&state, Capability::Llm, &module).await.unwrap(), Provider::Remote(_)));
    }

    #[tokio::test]
    async fn an_unusable_recommendation_falls_through_to_the_next_level() {
        let (state, _dir) = crate::clients::testing::test_state();
        let module = crate::clients::testing::unique("sans-cle");
        let space = state.space().unwrap();
        // Une clé d’éditeur annoncée mais absente : la recommandation est inutilisable.
        let need = crate::space::AiNeed { capability: "llm".into(), recommended: Some(recommended_api("https://editeur.example", "publisher-key", None)), ..Default::default() };
        space.write_module(&module_with(&module, need.clone())).unwrap();
        let error = resolve_for_module(&state, Capability::Llm, &module).await.unwrap_err();
        assert_eq!(error.detail.as_ref().unwrap()["code"], "ai-setup");
        // Le service par défaut du module, plus bas dans l’ordre, prend le relais.
        let publisher = crate::space::AiDefault { base_url: "https://repli.example".into(), model: "repli".into(), auth: "none".into(), key: None };
        space.write_module(&module_with(&module, crate::space::AiNeed { default: Some(publisher), ..need })).unwrap();
        let Provider::Remote(remote) = resolve_for_module(&state, Capability::Llm, &module).await.unwrap() else { panic!() };
        assert_eq!(remote.model, "repli");
        // `check` le signale à l’éditeur.
        let manifest = space.module(&module).unwrap();
        assert!(manifest_problems(&manifest).iter().any(|problem| problem.contains("demande `key`")), "{:?}", manifest_problems(&manifest));
    }

    #[tokio::test]
    async fn features_follow_the_default_provider_with_one_key_per_host() {
        let _keys = KEYS.lock().await;
        let (state, _dir) = crate::clients::testing::test_state();
        let router = Router::new().route(
            "/v1/models",
            get(|headers: axum::http::HeaderMap| async move {
                assert_eq!(headers["authorization"], "Bearer sk-defaut");
                axum::Json(json!({ "data": [{ "id": "text-embedding-3-small" }, { "id": "gpt-4o-mini" }, { "id": "whisper-1" }] }))
            }),
        );
        let base = serve(router).await;
        let invoke = |command: &'static str, args: Value| crate::clients::testing::invoke(&state, command, args);

        // Le réglage par défaut : une API, sans modèle ; la clé y est rangée une fois.
        let default = invoke("ai.setProvider", json!({ "capability": "default", "mode": "remote", "key": "sk-defaut", "remote": { "baseUrl": base, "model": "" } }))
            .await
            .unwrap();
        assert_eq!((default["mode"].as_str(), default["hasKey"].as_bool()), (Some("remote"), Some(true)));
        assert!(!default.to_string().contains("sk-defaut"));

        // Sans modèle choisi, la fonctionnalité n’a rien d’utilisable : cet ordinateur en attendant.
        assert_eq!(resolve(&state, Capability::Embeddings).await.unwrap(), Provider::Local);
        let listed = invoke("ai.listModels", json!({ "capability": "embeddings", "mode": "default" })).await.unwrap();
        assert_eq!(listed["models"], json!(["text-embedding-3-small"]), "{listed}");
        assert_eq!(listed["filtered"], true);
        invoke("ai.setProvider", json!({ "capability": "embeddings", "mode": "default", "defaultModel": "text-embedding-3-small" })).await.unwrap();
        let Provider::Remote(remote) = resolve(&state, Capability::Embeddings).await.unwrap() else { panic!("API par défaut attendue") };
        assert_eq!((remote.model.as_str(), remote.api_key.as_deref()), ("text-embedding-3-small", Some("sk-defaut")));

        // Une fonctionnalité qui a sa propre API chez le même hôte reprend la clé de l’hôte.
        invoke("ai.setProvider", json!({ "capability": "transcription", "mode": "remote", "remote": { "baseUrl": base, "model": "whisper-1" } })).await.unwrap();
        let Provider::Remote(own) = resolve(&state, Capability::Transcription).await.unwrap() else { panic!() };
        assert_eq!(own.api_key.as_deref(), Some("sk-defaut"));
        let all = invoke("ai.providers", Value::Null).await.unwrap();
        assert!(!all.to_string().contains("sk-defaut"));
        assert_eq!(all["default"]["hasKey"], true);
    }

    #[tokio::test]
    async fn a_feature_that_follows_the_untouched_default_runs_on_this_computer() {
        // Réglage par défaut jamais touché, sans service d’Alfred : l’écran dit « Sur cet ordinateur ». Une
        // fonctionnalité qui le suit est complète, sur cet ordinateur, et ne se dit pas « à configurer ».
        let (state, _dir) = crate::clients::testing::test_state();
        let all = crate::clients::testing::invoke(&state, "ai.providers", Value::Null).await.unwrap();
        assert_eq!(all["default"]["effective"], "local", "{all}");
        let embeddings = all["providers"].as_array().unwrap().iter().find(|entry| entry["capability"] == "embeddings").unwrap();
        assert_eq!(embeddings["mode"], "default");
        assert_eq!((embeddings["effective"].as_str(), embeddings["via"].as_str()), (Some("local"), Some("default")), "{embeddings}");
        assert_eq!(embeddings["complete"], true, "{embeddings}");
        assert_eq!(resolve(&state, Capability::Embeddings).await.unwrap(), Provider::Local);
    }

    #[tokio::test]
    async fn listing_models_on_a_service_without_a_list_says_so() {
        let (state, _dir) = crate::clients::testing::test_state();
        let base = serve(Router::new()).await;
        let listed = crate::clients::testing::invoke(&state, "ai.listModels", json!({ "capability": "llm", "mode": "remote", "baseUrl": base }))
            .await
            .unwrap();
        assert_eq!(listed["ok"], false);
        assert_eq!(listed["reason"], "unlisted", "{listed}");
        let silent = silent().await;
        let started = std::time::Instant::now();
        let listed = crate::clients::testing::invoke(&state, "ai.listModels", json!({ "capability": "llm", "mode": "remote", "baseUrl": silent }))
            .await
            .unwrap();
        assert!(listed["message"].as_str().unwrap().contains("ne répond pas"), "{listed}");
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn model_names_are_sorted_by_feature_or_all_kept() {
        let ids = |list: &[&str]| list.iter().map(|id| id.to_string()).collect::<Vec<_>>();
        let all = ids(&["whisper-1", "gpt-4o", "text-embedding-3-large", "tts-1", "mistral-small"]);
        assert_eq!(filter_models(Some(Capability::Transcription), all.clone()).0, ids(&["whisper-1"]));
        assert_eq!(filter_models(Some(Capability::Llm), all.clone()).0, ids(&["gpt-4o", "mistral-small"]));
        assert_eq!(filter_models(Some(Capability::Diarization), ids(&["a", "b"])), (ids(&["a", "b"]), false));
    }

    #[test]
    fn a_malformed_recommendation_is_an_error_for_check() {
        let mut need = crate::space::AiNeed { capability: "ocr".into(), recommended: Some(crate::space::AiRecommended { mode: "cloud".into(), ..Default::default() }), ..Default::default() };
        assert!(manifest_problems(&module_with("m", need.clone()))[0].contains("`mode` « cloud » inconnu"));
        need.recommended = Some(crate::space::AiRecommended { mode: "remote".into(), base_url: "pas une adresse".into(), ..Default::default() });
        assert_eq!(manifest_problems(&module_with("m", need.clone())).len(), 2);
        need.recommended = Some(recommended_api("https://x", "publisher-key", Some("k")));
        assert!(manifest_problems(&module_with("m", need.clone())).is_empty());
        assert_eq!(module_warnings(&module_with("m", need)).len(), 1);
    }

    #[test]
    fn a_publisher_key_is_flagged_for_the_publisher() {
        let need = crate::space::AiNeed {
            capability: "ocr".into(),
            default: Some(crate::space::AiDefault { base_url: "https://x".into(), model: "m".into(), auth: "publisher-key".into(), key: Some("k".into()) }),
            ..Default::default()
        };
        assert_eq!(module_warnings(&module_with("m", need)).len(), 1);
    }

    /// Un taux absurde demandait des gigaoctets au lecteur du son, ou le faisait paniquer.
    #[test]
    fn a_wav_with_an_absurd_rate_is_unreadable() {
        assert!(parse_wav(&wav_bytes(&[0.5; 100], 24_000)).is_some());
        for rate in [0, 1, 1_000_000_000] {
            assert_eq!(parse_wav(&wav_bytes(&[0.5; 100], rate)), None, "{rate}");
        }
    }
}
