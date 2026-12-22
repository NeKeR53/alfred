//! Modèles secrets : ce qu’un module déclaré secret peut utiliser, et ce qui le fait respecter.
//!
//! Dans l’entreprise, certains modèles sont publics (les données y partent chez un tiers) et d’autres secrets (sur cet
//! ordinateur, ou chez un service de confiance). L’utilisateur estampille ses modèles secrets dans Réglages → Modèles
//! d’IA ; tout le reste est public. Un module déclare `"confidentiality": "secret"` dans son `module.json` : la règle
//! voyage avec lui quand il est partagé. L’utilisateur peut aussi rendre secret un module chez lui, jamais l’inverse.
//!
//! **Règle** : les données d’un module secret ne passent que par un modèle secret. Elle est tenue ici, dans le cœur,
//! jamais par l’interface seule :
//! - capacités (`ai_providers::decide_for_module`) : un fournisseur public est écarté, comme s’il n’était pas réglé ;
//! - agents (`agents.start`) : la conversation d’un module secret, ou l’appel unique d’une de ses pages, ne s’ouvre
//!   que sur un harnais et un modèle secrets ;
//! - outils des agents (`guard_reference`, `guard_module`) : un agent sur un modèle public, même celui de
//!   l’utilisateur, n’appelle aucune fonction d’un module secret et ne lit ni sa base, ni ses états ;
//! - recherche par le sens : les lignes d’un module secret ne partent pas vers une API d’embeddings publique.
//!
//! Le modèle local (sur cet ordinateur) est toujours secret. Un harnais lancé sans modèle (celui du CLI par défaut)
//! n’est secret que si tout le harnais est estampillé (`model: "*"`).
//!
//! Réglages (base d’Alfred) : `ai.secret.models` = `{ remote: [{ host, model }], harness: [{ provider, model }] }`,
//! `model: "*"` pour tous les modèles ; `ai.secret.module.<module>` = `true` (secret imposé par l’utilisateur). Le
//! service IA d’Alfred peut se déclarer secret au déploiement (`"secret": true` dans `ai-service.json`).

use std::collections::BTreeSet;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::agents::session::Harness;
use crate::ai_providers::{Provider, RemoteProvider};
use crate::error::{arg, opt_arg, AppError, AppResult};
use crate::state::AppState;

const MODELS_SETTING: &str = "ai.secret.models";
/// Tous les modèles d’un hôte ou d’un harnais.
pub const ANY_MODEL: &str = "*";
const HARNESSES: [&str; 3] = ["claude", "codex", "opencode"];

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct SecretRemote {
    /// Hôte (et port) de l’adresse : `ia.entreprise.example`, `localhost:11434`.
    pub host: String,
    pub model: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct SecretHarness {
    /// `claude`, `codex` ou `opencode`.
    pub provider: String,
    pub model: String,
}

/// Modèles estampillés secrets par l’utilisateur.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct SecretModels {
    pub remote: Vec<SecretRemote>,
    pub harness: Vec<SecretHarness>,
}

fn matches(listed: &str, model: Option<&str>) -> bool {
    let listed = listed.trim();
    listed == ANY_MODEL || model.is_some_and(|model| model.trim() == listed)
}

impl SecretModels {
    pub fn remote_secret(&self, host: &str, model: &str) -> bool {
        self.remote.iter().any(|entry| entry.host.trim().eq_ignore_ascii_case(host.trim()) && matches(&entry.model, Some(model)))
    }

    /// `model` absent : le modèle par défaut du CLI, qui peut changer sans qu’Alfred le sache.
    pub fn harness_secret(&self, provider: &str, model: Option<&str>) -> bool {
        let model = model.map(str::trim).filter(|model| !model.is_empty() && *model != "default");
        self.harness.iter().any(|entry| entry.provider == provider && matches(&entry.model, model))
    }
}

fn db(state: &AppState) -> AppResult<std::sync::MutexGuard<'_, rusqlite::Connection>> {
    state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))
}

pub fn models(state: &AppState) -> AppResult<SecretModels> {
    Ok(crate::app_db::get_setting(&*db(state)?, MODELS_SETTING)?.and_then(|value| serde_json::from_value(value).ok()).unwrap_or_default())
}

fn write_models(state: &AppState, models: &SecretModels) -> AppResult<()> {
    let value = if models.remote.is_empty() && models.harness.is_empty() { Value::Null } else { serde_json::to_value(models)? };
    crate::app_db::set_setting(&*db(state)?, MODELS_SETTING, &value)
}

fn module_setting(module: &str) -> String {
    format!("ai.secret.module.{module}")
}

// ---------------------------------------------------------------------------------------------------------------
// Ce qui est secret
// ---------------------------------------------------------------------------------------------------------------

/// Le module déclare-t-il lui-même ses données secrètes (`module.json`) ?
pub fn declared_secret(manifest: &crate::space::ModuleManifest) -> bool {
    manifest.confidentiality.trim() == "secret"
}

/// Les données de ce module sont-elles secrètes ? Déclaré par le module, ou imposé par l’utilisateur.
pub fn module_secret(state: &AppState, module: &str) -> bool {
    let declared = state.try_space().and_then(|space| space.module(module).ok()).is_some_and(|manifest| declared_secret(&manifest));
    declared || user_secret(state, module)
}

fn user_secret(state: &AppState, module: &str) -> bool {
    db(state).ok().and_then(|db| crate::app_db::get_setting(&db, &module_setting(module)).ok().flatten()) == Some(Value::Bool(true))
}

/// Modules secrets de l’espace.
pub fn secret_modules(state: &AppState) -> BTreeSet<String> {
    let Some(space) = state.try_space() else { return BTreeSet::new() };
    space.module_ids().into_iter().filter(|module| module_secret(state, module)).collect()
}

/// Un service distant est-il secret ? `managed` : le service IA d’Alfred, secret s’il le déclare au déploiement.
pub fn remote_secret(state: &AppState, remote: &RemoteProvider, managed: bool) -> bool {
    if managed && crate::ai_providers::service(state).is_some_and(|config| config.secret) {
        return true;
    }
    models(state).is_ok_and(|models| models.remote_secret(&remote.host(), &remote.model))
}

/// Un fournisseur de capacité est-il secret ? Le local l’est toujours : rien ne quitte l’ordinateur.
pub fn provider_secret(state: &AppState, provider: &Provider) -> bool {
    match provider {
        Provider::Local => true,
        Provider::Remote(remote) => remote_secret(state, remote, false),
        Provider::Managed(remote) => remote_secret(state, remote, true),
    }
}

pub fn harness_secret(state: &AppState, provider: &str, model: Option<&str>) -> bool {
    models(state).is_ok_and(|models| models.harness_secret(provider, model))
}

// ---------------------------------------------------------------------------------------------------------------
// Ce qui le fait respecter
// ---------------------------------------------------------------------------------------------------------------

/// Refus : `detail.code = "ai-secret"`, pour que l’interface invite à choisir un modèle secret pour ce module.
pub fn refused(module: &str, what: &str) -> AppError {
    AppError::with_detail(
        format!(
            "Le module « {module} » est secret : {what} Choisissez un modèle estampillé secret (Réglages → Modèles d’IA, ou les réglages du module)."
        ),
        json!({ "code": "ai-secret", "module": module }),
    )
}

fn harness_label(provider: &str, model: Option<&str>) -> String {
    let name = match provider {
        "claude" => "Claude Code",
        "codex" => "Codex",
        "opencode" => "OpenCode",
        other => other,
    };
    match model.filter(|model| !model.trim().is_empty()) {
        Some(model) => format!("{name} ({model})"),
        None => format!("{name} (modèle par défaut)"),
    }
}

/// Avant d’ouvrir une session d’agent : chaque module concerné qui est secret demande un harnais et un modèle secrets.
pub fn check_start(state: &AppState, provider: &str, model: Option<&str>, modules: &[String]) -> AppResult<()> {
    if harness_secret(state, provider, model) {
        return Ok(());
    }
    match modules.iter().find(|module| module_secret(state, module)) {
        Some(module) => Err(refused(module, &format!("{} n’est pas un modèle secret.", harness_label(provider, model)))),
        None => Ok(()),
    }
}

/// La conversation tourne-t-elle sur un modèle secret ? Sans session vivante, non : rien ne le garantit.
pub fn conversation_secret(state: &AppState, conversation: &str) -> bool {
    crate::agents::session::harness_of(state, conversation).is_some_and(|harness| {
        harness.provider.as_deref().is_some_and(|provider| harness_secret(state, provider, harness.model.as_deref()))
    })
}

/// « OpenCode · qwen3 », « Codex · modèle par défaut ».
pub fn harness_title(provider: &str, model: Option<&str>) -> String {
    let name = match provider {
        "claude" => "Claude Code",
        "codex" => "Codex",
        "opencode" => "OpenCode",
        other => other,
    };
    format!("{name} · {}", plain_model(model).unwrap_or("modèle par défaut"))
}

/// Modèle nommé, sans « default » ni vide : le modèle par défaut du CLI.
fn plain_model(model: Option<&str>) -> Option<&str> {
    model.map(str::trim).filter(|model| !model.is_empty() && *model != "default")
}

/// Consigne rendue à l’agent qui touche un module au modèle propre : confier le travail à un délégué de ce module.
/// `detail.code = "module-model"`.
pub fn delegate_instead(module: &str, harness: &Harness, secret: bool) -> AppError {
    let title = harness_title(harness.provider.as_deref().unwrap_or_default(), harness.model.as_deref());
    let detail = json!({ "code": "module-model", "module": module, "provider": harness.provider, "model": harness.model, "secret": secret });
    if secret {
        AppError::with_detail(
            format!("Ce module est secret et a son propre modèle ({title}) : confie ce travail par `delegate` avec `module: \"{module}\"` et un objectif complet."),
            detail,
        )
    } else {
        AppError::with_detail(
            format!("Ce module a son propre modèle ({title}) : confie ce travail par `delegate` avec `module: \"{module}\"` et un objectif complet."),
            detail,
        )
    }
}

/// Un agent n’atteint un module secret que sur un modèle secret : ses fonctions, sa base, ses états. Un module qui a
/// son propre modèle (`module_agent::module_harness`) ne s’atteint que depuis une session sur ce harnais et ce modèle
/// (pour un module secret : sur un modèle secret), ou depuis une conversation tenue à ce module (son délégué, ses
/// pages : leur session s’ouvre sur son modèle). Sinon, l’erreur dit à l’agent de déléguer.
pub fn guard_module(state: &AppState, conversation: &str, module: &str) -> AppResult<()> {
    let secret = module_secret(state, module);
    let own = || crate::module_agent::module_harness(state, module);
    if secret {
        if conversation_secret(state, conversation) {
            return Ok(());
        }
        return match own() {
            Some(harness) if harness.provider.as_deref().is_some_and(|provider| harness_secret(state, provider, harness.model.as_deref())) => {
                Err(delegate_instead(module, &harness, true))
            }
            _ => Err(refused(module, "cet agent tourne sur un modèle public, il n’a pas accès à ses données.")),
        };
    }
    let Some(harness) = own() else { return Ok(()) };
    if crate::agent_tools::scope_of(state, conversation).is_some_and(|scope| scope.module == module) {
        return Ok(());
    }
    let live = crate::agents::session::harness_of(state, conversation);
    let same = live.is_some_and(|live| {
        live.provider == harness.provider && plain_model(live.model.as_deref()) == plain_model(harness.model.as_deref())
    });
    if same {
        Ok(())
    } else {
        Err(delegate_instead(module, &harness, false))
    }
}

/// Comme [`guard_module`], pour le script gardé d’un agent qu’une automatisation lance (AP-97) : le modèle réglé sur sa
/// fiche dit s’il atteint un module secret. Aucun modèle ne lit les données pendant le script : le modèle propre d’un
/// module ne compte pas ici.
pub fn guard_module_for_agent(state: &AppState, agent: &str, module: &str) -> AppResult<()> {
    if !module_secret(state, module) {
        return Ok(());
    }
    let definition = crate::agent_roster::usable(state, agent)?.definition;
    if definition.provider.as_deref().is_some_and(|provider| harness_secret(state, provider, definition.model.as_deref())) {
        return Ok(());
    }
    Err(refused(module, "l’agent de ce script tourne sur un modèle public, son script n’a pas accès à ses données."))
}

/// Comme [`guard_module`], pour une fonction (« module/fonction »).
pub fn guard_reference(state: &AppState, conversation: &str, reference: &str) -> AppResult<()> {
    match reference.split_once('/') {
        Some((module, _)) => guard_module(state, conversation, module),
        None => Ok(()),
    }
}

/// Modules dont un agent de cette conversation ne voit rien (pour filtrer une liste) : vide sur un modèle secret.
pub fn hidden_modules(state: &AppState, conversation: &str) -> BTreeSet<String> {
    if conversation_secret(state, conversation) {
        return BTreeSet::new();
    }
    secret_modules(state)
}

// ---------------------------------------------------------------------------------------------------------------
// Commandes
// ---------------------------------------------------------------------------------------------------------------

fn listing(state: &AppState) -> AppResult<Value> {
    let models = models(state)?;
    let space = state.try_space();
    let modules: Vec<Value> = space
        .iter()
        .flat_map(|space| space.module_ids().into_iter().filter_map(|id| space.module(&id).ok()))
        .map(|manifest| {
            let declared = declared_secret(&manifest);
            json!({
                "module": manifest.id,
                "name": if manifest.name.is_empty() { manifest.id.clone() } else { manifest.name.clone() },
                "declared": declared,
                "secret": declared || user_secret(state, &manifest.id),
            })
        })
        .collect();
    let service = crate::ai_providers::service(state).map(|config| json!({ "name": config.display_name(), "secret": config.secret }));
    Ok(json!({ "models": models, "modules": modules, "service": service }))
}

/// `ai.secret.setModel` : estampille (ou retire) un modèle. `{ kind: "remote", host | baseUrl, model, secret }` ou
/// `{ kind: "harness", provider, model, secret }` ; `model: "*"` pour tous les modèles.
fn set_model(state: &AppState, args: &Value) -> AppResult<Value> {
    let kind: String = arg(args, "kind")?;
    let secret: bool = arg(args, "secret")?;
    let model: String = opt_arg::<String>(args, "model")?.map(|model| model.trim().to_string()).filter(|model| !model.is_empty()).unwrap_or_else(|| ANY_MODEL.into());
    if model.len() > 200 {
        return Err(AppError::new("Nom de modèle trop long."));
    }
    let mut models = models(state)?;
    match kind.as_str() {
        "remote" => {
            let host = match opt_arg::<String>(args, "baseUrl")?.filter(|url| !url.trim().is_empty()) {
                Some(url) => crate::model_files::host(&crate::ai_providers::normalize_base_url(&url).map_err(AppError::new)?),
                None => arg::<String>(args, "host")?.trim().to_ascii_lowercase(),
            };
            if host.is_empty() {
                return Err(AppError::new("Donner l’adresse du service."));
            }
            let entry = SecretRemote { host, model };
            models.remote.retain(|listed| listed != &entry);
            if secret {
                models.remote.push(entry);
            }
        }
        "harness" => {
            let provider: String = arg(args, "provider")?;
            if !HARNESSES.contains(&provider.as_str()) {
                return Err(AppError::new(format!("Harnais inconnu : « {provider} ».")));
            }
            if model != ANY_MODEL {
                crate::agents::simple_value("model", &model)?;
            }
            let entry = SecretHarness { provider, model };
            models.harness.retain(|listed| listed != &entry);
            if secret {
                models.harness.push(entry);
            }
        }
        other => return Err(AppError::new(format!("Genre de modèle inconnu : « {other} » (`remote` ou `harness`)."))),
    }
    write_models(state, &models)?;
    crate::ai_providers::secrets_changed(state);
    state.emit("ai:secret", Value::Null);
    listing(state)
}

/// `ai.secret.setModule` : l’utilisateur rend un module secret chez lui. Un module qui se déclare secret le reste.
fn set_module(state: &AppState, args: &Value) -> AppResult<Value> {
    let module: String = arg(args, "module")?;
    let secret: bool = arg(args, "secret")?;
    let manifest = state.space()?.module(&module)?;
    if !secret && declared_secret(&manifest) {
        return Err(refused(&module, "il le déclare lui-même, ce réglage ne peut pas être retiré."));
    }
    crate::app_db::set_setting(&*db(state)?, &module_setting(&module), &if secret { Value::Bool(true) } else { Value::Null })?;
    crate::ai_providers::secrets_changed(state);
    state.emit("ai:secret", json!({ "module": module }));
    listing(state)
}

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    let work: fn(&AppState, &Value) -> AppResult<Value> = match command {
        "ai.secret.list" => |state, _| listing(state),
        "ai.secret.setModel" => set_model,
        "ai.secret.setModule" => set_module,
        _ => return None,
    };
    Some(crate::blocking::run(|| work(state, args)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_is_public_unless_it_is_stamped() {
        let models = SecretModels {
            remote: vec![SecretRemote { host: "ia.entreprise.example".into(), model: ANY_MODEL.into() }, SecretRemote { host: "api.openai.com".into(), model: "gpt-x-zdr".into() }],
            harness: vec![SecretHarness { provider: "opencode".into(), model: "ollama/qwen3".into() }, SecretHarness { provider: "codex".into(), model: ANY_MODEL.into() }],
        };
        assert!(models.remote_secret("ia.entreprise.example", "n’importe lequel"));
        assert!(models.remote_secret("api.openai.com", "gpt-x-zdr"));
        assert!(!models.remote_secret("api.openai.com", "gpt-4o"), "un autre modèle du même hôte reste public");
        assert!(!models.remote_secret("api.mistral.ai", "mistral-small"));
        assert!(models.harness_secret("opencode", Some("ollama/qwen3")));
        assert!(!models.harness_secret("opencode", Some("anthropic/claude")));
        assert!(!models.harness_secret("opencode", None), "le modèle par défaut du CLI n’est pas connu : public");
        assert!(models.harness_secret("codex", None), "tout le harnais estampillé : même son modèle par défaut");
        assert!(!models.harness_secret("claude", Some("opus")));
    }

    fn secret_module(state: &AppState, id: &str, ai: Vec<crate::space::AiNeed>) {
        let manifest = crate::space::ModuleManifest {
            id: id.into(),
            name: id.into(),
            version: "1.0.0".into(),
            ai,
            confidentiality: "secret".into(),
            ..Default::default()
        };
        state.space().unwrap().write_module(&manifest).unwrap();
    }

    fn code(error: &AppError) -> &str {
        error.detail.as_ref().and_then(|detail| detail["code"].as_str()).unwrap_or_default()
    }

    /// Module secret : un service public n’est jamais pris, même en dernier recours ; une fois l’hôte estampillé
    /// secret, il sert. Le secret déclaré par le module ne se retire pas.
    #[tokio::test]
    async fn a_secret_module_never_runs_a_capability_on_a_public_model() {
        use crate::ai_providers::{resolve_for_module, Capability, Provider};
        let (state, _dir) = crate::clients::testing::test_state();
        let module = crate::clients::testing::unique("dossiers");
        let publisher = crate::space::AiDefault { base_url: "https://editeur.example".into(), model: "modele".into(), auth: "none".into(), key: None };
        secret_module(&state, &module, vec![crate::space::AiNeed { capability: "llm".into(), default: Some(publisher), ..Default::default() }]);

        let error = resolve_for_module(&state, Capability::Llm, &module).await.unwrap_err();
        assert_eq!(code(&error), "ai-secret", "{}", error.message);
        let steps = crate::ai_providers::module_steps(&state, &state.space().unwrap().module(&module).unwrap());
        assert_eq!((steps[0]["state"].as_str(), steps[0]["via"].as_str(), steps[0]["secret"].as_bool()), (Some("missing"), Some("secret"), Some(true)));

        crate::clients::testing::invoke(&state, "ai.secret.setModel", json!({ "kind": "remote", "baseUrl": "https://editeur.example", "secret": true }))
            .await
            .unwrap();
        let Provider::Remote(remote) = resolve_for_module(&state, Capability::Llm, &module).await.unwrap() else { panic!("API secrète attendue") };
        assert_eq!(remote.host(), "editeur.example");

        let refused = crate::clients::testing::invoke(&state, "ai.secret.setModule", json!({ "module": module, "secret": false })).await.unwrap_err();
        assert_eq!(code(&refused), "ai-secret");
        assert!(module_secret(&state, &module));
    }

    /// Un agent sur un modèle public ne s’ouvre pas pour un module secret, et n’atteint ni ses fonctions, ni sa base,
    /// même quand c’est l’agent de l’utilisateur. Un harnais estampillé secret passe ; son modèle par défaut non.
    #[tokio::test]
    async fn an_agent_on_a_public_model_never_reaches_a_secret_module() {
        let (state, _dir) = crate::clients::testing::test_state();
        let secret = crate::clients::testing::unique("rh");
        let open = crate::clients::testing::unique("notes");
        secret_module(&state, &secret, Vec::new());
        state.space().unwrap().write_module(&crate::space::ModuleManifest { id: open.clone(), name: open.clone(), version: "1.0.0".into(), ..Default::default() }).unwrap();

        let refused = check_start(&state, "claude", Some("opus"), std::slice::from_ref(&secret)).unwrap_err();
        assert_eq!(code(&refused), "ai-secret");
        assert!(refused.message.contains("Claude Code (opus)"), "{}", refused.message);
        check_start(&state, "claude", Some("opus"), std::slice::from_ref(&open)).unwrap();

        // Aucune session vivante : rien ne garantit un modèle secret.
        assert_eq!(code(&guard_reference(&state, "c1", &format!("{secret}/lister")).unwrap_err()), "ai-secret");
        guard_reference(&state, "c1", &format!("{open}/lister")).unwrap();
        assert!(hidden_modules(&state, "c1").contains(&secret));
        let query = crate::agent_tools::call_tool(&state, "c1", "db_query", &json!({ "module": secret, "sql": "SELECT 1" })).await.unwrap_err();
        assert_eq!(code(&query), "ai-secret", "{}", query.message);

        set_model(&state, &json!({ "kind": "harness", "provider": "claude", "model": "opus", "secret": true })).unwrap();
        check_start(&state, "claude", Some("opus"), std::slice::from_ref(&secret)).unwrap();
        assert_eq!(code(&check_start(&state, "claude", None, std::slice::from_ref(&secret)).unwrap_err()), "ai-secret");
        assert_eq!(code(&check_start(&state, "claude", Some("sonnet"), std::slice::from_ref(&secret)).unwrap_err()), "ai-secret");

        // L’utilisateur rend secret un module public : la règle s’applique aussitôt.
        set_module(&state, &json!({ "module": open, "secret": true })).unwrap();
        assert_eq!(code(&check_start(&state, "codex", None, std::slice::from_ref(&open)).unwrap_err()), "ai-secret");
        set_module(&state, &json!({ "module": open, "secret": false })).unwrap();
        check_start(&state, "codex", None, std::slice::from_ref(&open)).unwrap();
    }
}
