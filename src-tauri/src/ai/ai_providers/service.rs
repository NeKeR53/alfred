//! Le service IA fourni avec Alfred : d’où vient sa configuration, sa clé, et ce qu’il propose.

use super::*;
use crate::ai::adapters::deployment;

/// Fichier de déploiement, dans le dossier de données d’Alfred ou à côté de l’application.
pub const SERVICE_FILE: &str = "ai-service.json";
/// Entrée du trousseau qui garde la clé du service (`{"key": …, "baseUrl": …}`).
pub(super) const SERVICE_SECRET: &str = "ai-service-key";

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
        if self.name.trim().is_empty() { crate::kernel::i18n::fr("Service IA d’Alfred").into() } else { self.name.trim().to_string() }
    }

    pub(super) fn model(&self, capability: Capability) -> Option<&str> {
        self.models.get(capability.id()).map(|model| model.trim()).filter(|model| !model.is_empty())
    }

    pub(super) fn needs_key(&self) -> bool {
        self.auth != "none"
    }

    pub(super) fn from_variables(get: impl Fn(&str) -> Option<String>) -> Option<Self> {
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

/// Lit la configuration du service : variables au lancement, fichier, puis variables du build.
pub(super) fn read_service(data_dir: &std::path::Path) -> Option<ServiceConfig> {
    let from_file = || {
        deployment::deployment_files(deployment::launch_variable("ALFRED_AI_SERVICE_CONFIG"), data_dir, SERVICE_FILE).into_iter().find_map(|path| {
            let text = deployment::deployment_text(&path)?;
            match serde_json::from_str::<ServiceConfig>(&text) {
                Ok(config) => Some(config),
                Err(error) => {
                    log::warn!("service IA : {} illisible ({error})", path.display());
                    None
                }
            }
        })
    };
    ServiceConfig::from_variables(deployment::launch_variable)
        .or_else(from_file)
        .or_else(|| ServiceConfig::from_variables(deployment::built_variable))
        .filter(|config| normalize_base_url(&config.base_url).is_ok())
}

pub(super) fn service_slot() -> &'static Mutex<HashMap<std::path::PathBuf, Option<ServiceConfig>>> {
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
    let secrets = state.port::<dyn Secrets>();
    if secrets.read(SERVICE_SECRET)?.as_ref() != Some(&wanted) {
        secrets.write(SERVICE_SECRET, &wanted)?;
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
pub(super) fn service_auth(state: &AppState, config: &ServiceConfig, base_url: &str) -> AppResult<Option<String>> {
    if !config.needs_key() {
        return Ok(None);
    }
    let stored = state.port::<dyn Secrets>().read(SERVICE_SECRET)?;
    let matches = stored.as_ref().and_then(|secret| secret.get("baseUrl")).and_then(Value::as_str) == Some(base_url);
    let key = field(stored.as_ref(), "key")
        .filter(|_| matches)
        .map(str::to_string)
        .or_else(|| config.key.clone().map(|key| key.trim().to_string()).filter(|key| !key.is_empty()));
    key.map(Some).ok_or_else(|| AppError::new(format!("{} n’a pas de clé d’application.", config.display_name())))
}

/// Le service IA d’Alfred pour `capability`, s’il la propose et qu’il est prêt (clé présente).
pub(super) fn managed(state: &AppState, capability: Capability) -> AppResult<Option<RemoteProvider>> {
    let Some(config) = service(state) else { return Ok(None) };
    let Some(model) = config.model(capability) else { return Ok(None) };
    let base_url = normalize_base_url(&config.base_url).map_err(AppError::new)?;
    let Ok(api_key) = service_auth(state, &config, &base_url) else { return Ok(None) };
    Ok(Some(RemoteProvider { base_url, model: model.to_string(), api_key, voice: config.voice.clone() }))
}
