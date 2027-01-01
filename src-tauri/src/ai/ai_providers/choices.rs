//! Les réglages de l’utilisateur : le choix rangé pour chaque fonctionnalité, sa clé, et où elle tourne.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};

use super::cache::{cache, clear_cache};
use super::remote::normalize_base_url;
use super::service::{managed, service};
use crate::accounts::api::{field, Secrets};
use crate::ai::api::{Capability, Provider, RemoteProvider};
use crate::kernel::blocking::blocking;
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::state::AppState;

/// Un choix rangé dans la base (global ou pour un module).
#[derive(Clone, Debug, Default, Deserialize, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Stored {
    /// Fonctionnalité : `auto` (suit le réglage par défaut ; `default` à l’écran), `local`, `remote`, `managed` (le
    /// service IA d’Alfred). Réglage par défaut : `auto` (le service d’Alfred s’il existe, sinon cet ordinateur),
    /// `local`, `remote`, `managed`, et `here` après la reprise (cet ordinateur, sans que personne l’ait imposé : un
    /// service ajouté plus tard ne prend rien tout seul). Module : `auto` (proposition du module, puis la
    /// fonctionnalité), `capability` (la fonctionnalité, sans la proposition), `local`, `remote`, `publisher` (le
    /// service par défaut du module).
    pub(super) mode: String,
    pub(super) remote: Option<StoredRemote>,
    /// Fonctionnalité qui suit un réglage par défaut « API » : le modèle à demander à ce fournisseur.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(super) default_model: String,
}

#[derive(Clone, Debug, Default, Deserialize, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct StoredRemote {
    pub(super) base_url: String,
    pub(super) model: String,
    pub(super) format: String,
    /// Voix demandée au service (synthèse seulement) ; vide : celle du service.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(super) voice: String,
    /// La clé est celle rangée pour l’hôte de l’adresse, commune à toutes les fonctionnalités chez ce fournisseur : la
    /// changer ici la change pour toutes. Posé par la reprise d’une fonctionnalité qui suivait l’API par défaut.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(super) shared_key: bool,
}

impl Stored {
    pub(super) fn mode(&self) -> &str {
        match self.mode.as_str() {
            "local" | "remote" | "publisher" | "managed" | "capability" | "here" => &self.mode,
            // `default` (nom montré à l’écran) et l’ancien `auto` : suivre le niveau au-dessus.
            _ => "auto",
        }
    }
}

/// Où un choix est rangé : le réglage global d’une capacité, ou celui d’un module.
#[derive(Clone, Debug)]
pub(super) enum Scope {
    /// Le réglage par défaut de toutes les fonctionnalités : mode et fournisseur d’API (adresse, clé), sans modèle.
    Default,
    Global(Capability),
    Module(String, Capability),
}

impl Scope {
    pub(super) fn setting(&self) -> String {
        match self {
            Scope::Default => "ai.provider.default".into(),
            Scope::Global(capability) => capability.setting(),
            Scope::Module(module, capability) => format!("ai.module.{module}.{}", capability.id()),
        }
    }

    pub(super) fn secret(&self) -> String {
        match self {
            Scope::Default => "ai-provider-default".into(),
            Scope::Global(capability) => capability.secret(),
            Scope::Module(module, capability) => format!("ai-module-{module}-{}", capability.id()),
        }
    }

    pub(super) fn cache_key(&self, state: &AppState) -> (std::path::PathBuf, String) {
        (state.data_dir.clone(), self.setting())
    }
}

pub(super) fn read_stored(state: &AppState, scope: &Scope) -> AppResult<Stored> {
    let db = state.app_db()?;
    Ok(crate::kernel::app_db::get_typed(&db, &scope.setting())?.unwrap_or_default())
}

pub(super) fn write_stored(state: &AppState, scope: &Scope, stored: &Stored) -> AppResult<()> {
    let db = state.app_db()?;
    let value = if stored.mode() == "auto" && stored.remote.is_none() && stored.default_model.is_empty() {
        Value::Null
    } else {
        serde_json::to_value(stored)?
    };
    crate::kernel::app_db::set_setting(&db, &scope.setting(), &value)
}

pub(super) fn key_of(state: &AppState, scope: &Scope) -> AppResult<Option<String>> {
    let secret = state.port::<dyn Secrets>().read(&scope.secret())?;
    Ok(field(secret.as_ref(), "key").map(str::to_string).filter(|key| !key.trim().is_empty()))
}

/// Entrée du trousseau d’une clé rangée pour un hôte : une seule clé OpenAI sert à toutes les fonctionnalités.
pub(super) fn host_secret(base_url: &str) -> String {
    format!("ai-host-{}", crate::ai::model_files::host(base_url))
}

/// La clé d’un choix : la sienne, sinon celle rangée pour l’hôte de son adresse. Elle ne part qu’à cet hôte.
pub(super) fn key_for(state: &AppState, scope: &Scope, base_url: &str) -> AppResult<Option<String>> {
    match key_of(state, scope)? {
        Some(key) => Ok(Some(key)),
        None => host_key(state, base_url),
    }
}

/// La clé rangée pour l’hôte de cette adresse.
pub(super) fn host_key(state: &AppState, base_url: &str) -> AppResult<Option<String>> {
    if base_url.trim().is_empty() {
        return Ok(None);
    }
    let secret = state.port::<dyn Secrets>().read(&host_secret(base_url))?;
    Ok(field(secret.as_ref(), "key").map(str::to_string).filter(|key| !key.trim().is_empty()))
}

/// La clé d’un choix enregistré, pour cette adresse : celle de l’hôte quand elle est commune (`shared_key`).
pub(super) fn choice_key(state: &AppState, scope: &Scope, remote: Option<&StoredRemote>, base_url: &str) -> AppResult<Option<String>> {
    if remote.is_some_and(|remote| remote.shared_key) { host_key(state, base_url) } else { key_for(state, scope, base_url) }
}

/// Le service de l’utilisateur rangé dans ce choix, avec sa clé.
pub(super) fn user_remote(state: &AppState, scope: &Scope, stored: &Stored) -> AppResult<Option<RemoteProvider>> {
    let Some(remote) = stored.remote.as_ref() else { return Ok(None) };
    let Ok(base_url) = normalize_base_url(&remote.base_url) else { return Ok(None) };
    let api_key = choice_key(state, scope, Some(remote), &base_url)?.map(|key| key.trim().to_string());
    Ok(Some(RemoteProvider { base_url, model: remote.model.trim().to_string(), api_key, voice: remote.voice.trim().to_string() }))
}

/// Un service qu’on peut appeler : une adresse et un modèle.
pub(super) fn usable(remote: RemoteProvider) -> Option<RemoteProvider> {
    (!remote.base_url.is_empty() && !remote.model.is_empty()).then_some(remote)
}

/// Le fournisseur d’API du réglage par défaut, avec le modèle demandé par la fonctionnalité.
pub(super) fn default_remote(state: &AppState, stored: &Stored, model: &str) -> AppResult<Option<RemoteProvider>> {
    let Some(mut remote) = user_remote(state, &Scope::Default, stored)? else { return Ok(None) };
    remote.model = model.trim().to_string();
    Ok(usable(remote))
}

/// Où tourne une fonctionnalité d’après les réglages de l’utilisateur, et ce qui le décide : son propre choix
/// (`capability`), sinon le réglage par défaut (`default`), sinon le service IA d’Alfred (`service`). `None` :
/// rien d’utilisable à ce niveau (API incomplète, pas de service) ; le point d’appel décide de la suite.
pub(super) fn decide_global(state: &AppState, capability: Capability) -> AppResult<(Option<Provider>, &'static str)> {
    let scope = Scope::Global(capability);
    let stored = read_stored(state, &scope)?;
    match stored.mode() {
        "local" => return Ok((Some(Provider::Local), "capability")),
        "remote" => return Ok((user_remote(state, &scope, &stored)?.and_then(usable).map(Provider::Remote), "capability")),
        "managed" => return Ok((managed(state, capability)?.map(Provider::Managed), "service")),
        _ => {}
    }
    let default = read_stored(state, &Scope::Default)?;
    match default.mode() {
        "local" => Ok((Some(Provider::Local), "default")),
        "remote" => Ok((default_remote(state, &default, &stored.default_model)?.map(Provider::Remote), "default")),
        // Personne n’a choisi : cet ordinateur, jamais un service arrivé après la reprise.
        "here" => Ok((None, "default")),
        _ => Ok((managed(state, capability)?.map(Provider::Managed), "service")),
    }
}

/// Ce que donne le réglage de la fonctionnalité, tel que l’écran le montre. Réglage par défaut jamais touché (`auto`)
/// et pas de service d’Alfred pour cette fonctionnalité, ou places reprises (`here`) : le défaut est cet ordinateur,
/// comme l’écran le dit ; la fonctionnalité qui le suit n’est pas « à configurer ».
pub(super) fn decide_shown(state: &AppState, capability: Capability) -> (Option<Provider>, &'static str) {
    let (decided, via) = decide_global(state, capability).unwrap_or((None, "none"));
    let is = |scope: &Scope, mode: &str| read_stored(state, scope).is_ok_and(|stored| stored.mode() == mode);
    let nobody_chose = || is(&Scope::Global(capability), "auto") && (is(&Scope::Default, "here") || (via == "service" && is(&Scope::Default, "auto")));
    if decided.is_none() && capability.has_local() && nobody_chose() {
        return (Some(Provider::Local), "default");
    }
    (decided, via)
}

/// Réglage de l’utilisateur pour une fonctionnalité, réglage par défaut compris. Rien d’utilisable : cet
/// ordinateur (le point d’appel garde son message d’installation).
pub(super) fn resolve_global(state: &AppState, capability: Capability) -> AppResult<Provider> {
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
    blocking(move || resolve_global(&state, capability)).await
}

/// Lit un choix envoyé par l’interface : `mode`, `remote: { baseUrl, model, voice }`, et pour une fonctionnalité
/// qui suit le réglage par défaut, `defaultModel`.
pub(super) fn given_choice(args: &Value, scope: &Scope) -> AppResult<Stored> {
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
pub(super) fn save_choice(state: &AppState, scope: &Scope, args: &Value) -> AppResult<()> {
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
                let secrets = state.port::<dyn Secrets>();
                secrets.write(&scope.secret(), &json!({ "key": text }))?;
                if let Some(remote) = stored.remote.as_ref().filter(|remote| !remote.base_url.is_empty()) {
                    secrets.write(&host_secret(&remote.base_url), &json!({ "key": text }))?;
                }
            }
            None => {
                let secrets = state.port::<dyn Secrets>();
                // La clé effacée l’est aussi pour son hôte, si c’est elle qui y est rangée.
                let removed = key_of(state, scope)?;
                if let (Some(removed), Some(remote)) = (removed, stored.remote.as_ref().filter(|remote| !remote.base_url.is_empty())) {
                    let host = host_secret(&remote.base_url);
                    let secret = secrets.read(&host)?;
                    if field(secret.as_ref(), "key") == Some(removed.as_str()) {
                        secrets.delete(&host)?;
                    }
                }
                secrets.delete(&scope.secret())?;
            }
        }
    }
    clear_cache(state);
    Ok(())
}

/// Range (ou efface) la clé commune d’une adresse. Le réglage par défaut chez ce fournisseur, s’il avait la même, suit.
pub(super) fn save_shared_key(state: &AppState, base_url: &str, key: Option<&str>) -> AppResult<()> {
    if base_url.is_empty() {
        return Ok(());
    }
    let previous = host_key(state, base_url)?;
    let default = read_stored(state, &Scope::Default)?.remote.unwrap_or_default();
    let follows = crate::ai::model_files::host(&default.base_url) == crate::ai::model_files::host(base_url) && previous.is_some() && key_of(state, &Scope::Default)? == previous;
    let mut entries = vec![host_secret(base_url)];
    if follows {
        entries.push(Scope::Default.secret());
    }
    let secrets = state.port::<dyn Secrets>();
    for entry in entries {
        match key {
            Some(text) => secrets.write(&entry, &json!({ "key": text }))?,
            None => secrets.delete(&entry)?,
        }
    }
    Ok(())
}
