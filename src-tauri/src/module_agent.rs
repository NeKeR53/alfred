//! Agent imposé par un module : `agent` de `module.json` (`{ autonomy, provider, model, effort }`), pour les
//! conversations de ses pages. Le créateur du module le règle dans la page de création ; la valeur voyage avec le
//! module publié et passe devant le choix de l’utilisateur.
//!
//! **Règle de sécurité** : `module.json` est modifiable par l’agent. Une autorisation imposée peut donc restreindre
//! librement, jamais élargir seule. Pour élargir (« Toujours demander » vers « Demander hors de ses dossiers »),
//! l’utilisateur l’accepte une fois, pour ce module et cette valeur : l’accord est gardé dans la base d’Alfred, comme
//! les dossiers accordés (réglage `agents.moduleConsents`). Tant qu’il manque, le choix de l’utilisateur s’applique.
//! L’autonomie totale (`auto`) n’est jamais imposée par un module. Le harnais, le modèle et l’effort imposés n’ont pas
//! cette contrainte ; le modèle d’un module secret reste vérifié ensuite par `ai_secret::check_start`.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::agents::session::Autonomy;
use crate::agents::Provider;
use crate::error::{arg, AppError, AppResult};
use crate::space::ModuleManifest;
use crate::state::AppState;

/// `agent` de `module.json`. Vide : rien d’imposé.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct ModuleAgent {
    /// `strict` (toujours demander), `workspace` (seulement son dossier) ou `ask` (demander hors de ses dossiers).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub autonomy: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

impl ModuleAgent {
    pub fn is_empty(&self) -> bool {
        self.autonomy.is_none() && self.provider.is_none() && self.model.is_none() && self.effort.is_none()
    }
}

/// Autorisations qu’un module peut imposer. `auto` n’en est pas.
const IMPOSABLE: [&str; 3] = ["strict", "workspace", "ask"];
const PROVIDERS: [&str; 3] = ["claude", "codex", "opencode"];

/// Erreurs de `agent` dans `module.json`, pour `check` et le menu.
pub fn problems(manifest: &ModuleManifest) -> Vec<String> {
    let agent = &manifest.agent;
    let mut problems = Vec::new();
    if let Some(autonomy) = &agent.autonomy {
        if autonomy == "auto" {
            problems.push(crate::i18n::fr("`agent.autonomy` « auto » refusé : l’autonomie totale ne se choisit que dans la saisie, par l’utilisateur.".to_string()));
        } else if !IMPOSABLE.contains(&autonomy.as_str()) {
            problems.push(crate::i18n::fr(format!("`agent.autonomy` « {autonomy} » inconnu : « strict », « workspace » ou « ask ».")));
        }
    }
    match &agent.provider {
        Some(provider) if !PROVIDERS.contains(&provider.as_str()) => {
            problems.push(crate::i18n::fr(format!("`agent.provider` « {provider} » inconnu : « claude », « codex » ou « opencode ».")));
        }
        None if agent.model.is_some() || agent.effort.is_some() => {
            problems.push(crate::i18n::fr("`agent.model` et `agent.effort` demandent `agent.provider` : un modèle appartient à un harnais.".to_string()));
        }
        _ => {}
    }
    for (name, value) in [("model", &agent.model), ("effort", &agent.effort)] {
        if let Some(value) = value {
            let valid = !value.is_empty()
                && value.len() <= 200
                && value.chars().all(|c| c.is_ascii_alphanumeric() || "-_.:/[]".contains(c));
            if !valid {
                problems.push(crate::i18n::fr(format!("`agent.{name}` invalide : « {value} ».")));
            }
        }
    }
    problems
}

/// Largeur d’une autorisation : plus le rang est haut, plus l’agent agit sans demander.
fn rank(autonomy: Autonomy) -> u8 {
    match autonomy {
        Autonomy::Strict => 0,
        Autonomy::Workspace => 1,
        Autonomy::Ask => 2,
        Autonomy::Auto => 3,
    }
}

fn parse(autonomy: &str) -> Option<Autonomy> {
    match autonomy {
        "strict" => Some(Autonomy::Strict),
        "workspace" => Some(Autonomy::Workspace),
        "ask" => Some(Autonomy::Ask),
        // `auto` n’est jamais imposé, même par un `module.json` écrit à la main.
        _ => None,
    }
}

const SETTING: &str = "agents.moduleConsents";

fn key(state: &AppState, module: &str) -> AppResult<String> {
    Ok(format!("{}|{module}", state.space()?.root.to_string_lossy()))
}

#[track_caller]

fn db(state: &AppState) -> AppResult<crate::held::Guard<'_, rusqlite::Connection>> {
    state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))
}

fn consents(state: &AppState) -> AppResult<serde_json::Map<String, Value>> {
    Ok(crate::app_db::get_setting(&*db(state)?, SETTING)?.and_then(|value| value.as_object().cloned()).unwrap_or_default())
}

/// Autorisation que l’utilisateur a acceptée pour ce module, dans l’espace ouvert.
pub fn consented(state: &AppState, module: &str) -> Option<String> {
    let key = key(state, module).ok()?;
    consents(state).ok()?.get(&key).and_then(Value::as_str).map(str::to_string)
}

fn set_consent(state: &AppState, module: &str, autonomy: Option<&str>) -> AppResult<()> {
    let key = key(state, module)?;
    let mut all = consents(state)?;
    match autonomy {
        Some(autonomy) => all.insert(key, json!(autonomy)),
        None => all.remove(&key),
    };
    crate::app_db::set_setting(&*db(state)?, SETTING, &Value::Object(all))
}

/// Autorisation d’une session : celle qu’impose le module si elle restreint, ou si l’utilisateur a accepté
/// l’élargissement ; sinon celle qu’il a demandée.
pub fn autonomy(state: &AppState, manifest: &ModuleManifest, requested: Autonomy) -> Autonomy {
    let Some(text) = manifest.agent.autonomy.as_deref() else { return requested };
    let Some(forced) = parse(text) else { return requested };
    if rank(forced) <= rank(requested) || consented(state, &manifest.id).as_deref() == Some(text) {
        forced
    } else {
        requested
    }
}

/// Préférence de l’utilisateur pour le modèle d’un module (réglages du module, rubrique « Modèles d’IA »).
pub fn model_setting(module: &str) -> String {
    format!("agents.module.{module}")
}

/// Harnais, modèle et effort propres à un module : ceux que son `module.json` impose (la session les prendra de toute
/// façon, `apply`), sinon ceux que l’utilisateur a réglés pour lui (`agents.module.<module>`). `None` : le module n’a
/// pas de modèle à lui.
pub fn module_harness(state: &AppState, module: &str) -> Option<crate::agents::session::Harness> {
    use crate::agents::session::Harness;
    let manifest = state.try_space()?.module(module).ok()?;
    let valid = |provider: &str| PROVIDERS.contains(&provider);
    if let Some(provider) = manifest.agent.provider.as_deref().filter(|provider| valid(provider)) {
        return Some(Harness { provider: Some(provider.into()), model: manifest.agent.model.clone(), effort: manifest.agent.effort.clone() });
    }
    let stored = crate::app_db::get_setting(&*db(state).ok()?, &model_setting(module)).ok().flatten()?;
    let text = |key: &str| {
        stored.get(key).and_then(Value::as_str).map(str::trim).filter(|value| !value.is_empty()).map(str::to_string)
    };
    let provider = text("provider").filter(|provider| valid(provider))?;
    let model = text("model").filter(|model| crate::agents::simple_value("modèle", model).is_ok());
    let effort = text("effort").filter(|effort| crate::agents::simple_value("effort", effort).is_ok());
    Some(Harness { provider: Some(provider), model, effort })
}

/// Applique au lancement d’une session de page ce que son module impose : autorisation, harnais, modèle, effort.
pub fn apply(
    state: &AppState,
    module: &str,
    provider: &mut Provider,
    model: &mut Option<String>,
    effort: &mut Option<String>,
    autonomy: &mut Autonomy,
) -> AppResult<()> {
    let Ok(manifest) = state.space()?.module(module) else { return Ok(()) };
    *autonomy = self::autonomy(state, &manifest, *autonomy);
    let agent = &manifest.agent;
    if let Some(forced) = &agent.provider {
        let Ok(forced) = serde_json::from_value::<Provider>(json!(forced)) else { return Ok(()) };
        if forced != *provider {
            *provider = forced;
            // Un autre harnais : le modèle et l’effort demandés étaient les siens.
            *model = None;
            *effort = None;
        }
        if agent.model.is_some() {
            model.clone_from(&agent.model);
        }
        if agent.effort.is_some() {
            effort.clone_from(&agent.effort);
        }
    }
    Ok(())
}

/// `moduleAgent.status` : ce que le module impose, et l’autorisation que l’utilisateur a acceptée.
fn autonomy_id(autonomy: Autonomy) -> &'static str {
    match autonomy {
        Autonomy::Strict => "strict",
        Autonomy::Workspace => "workspace",
        Autonomy::Ask => "ask",
        Autonomy::Auto => "auto",
    }
}

/// Réglages d’une conversation liée à un module, après ce qu’il impose : rendus par `agentModules.bind` pour que
/// l’interface montre ce que la session prendra. Une autorisation plus large sans accord n’est pas prise : elle revient
/// dans `awaiting`, et le choix de l’utilisateur reste. Sans harnais demandé, rien à résoudre.
pub fn resolve(state: &AppState, module: &str, args: &Value) -> AppResult<Value> {
    let Some(mut provider) = crate::error::opt_arg::<Provider>(args, "provider")? else { return Ok(Value::Null) };
    let mut model: Option<String> = crate::error::opt_arg(args, "model")?;
    let mut effort: Option<String> = crate::error::opt_arg(args, "effort")?;
    let mut autonomy: Autonomy = crate::error::opt_arg(args, "autonomy")?.unwrap_or_default();
    let requested = autonomy;
    apply(state, module, &mut provider, &mut model, &mut effort, &mut autonomy)?;
    let wanted = state.space()?.module(module).ok().and_then(|manifest| manifest.agent.autonomy);
    let awaiting =
        wanted.filter(|wanted| parse(wanted).is_some_and(|forced| forced != autonomy && rank(forced) > rank(requested)));
    Ok(json!({
        "provider": provider.id(),
        "model": model,
        "effort": effort,
        "autonomy": autonomy_id(autonomy),
        "awaiting": awaiting,
    }))
}

fn status(state: &AppState, args: &Value) -> AppResult<Value> {
    let module: String = arg(args, "module")?;
    let manifest = state.space()?.module(&module)?;
    Ok(json!({ "agent": manifest.agent, "consented": consented(state, &module) }))
}

/// `moduleAgent.consent` : l’utilisateur accepte l’autorisation que le module impose aujourd’hui. Seule l’interface
/// d’Alfred l’envoie (jamais une page ni un agent).
fn consent(state: &AppState, args: &Value) -> AppResult<Value> {
    let module: String = arg(args, "module")?;
    let manifest = state.space()?.module(&module)?;
    let Some(autonomy) = manifest.agent.autonomy.as_deref().filter(|value| parse(value).is_some()) else {
        return Err(AppError::new(format!("Le module « {module} » n’impose aucune autorisation à accepter.")));
    };
    set_consent(state, &module, Some(autonomy))?;
    Ok(json!({ "consented": autonomy }))
}

/// `moduleAgent.revoke` : retire l’accord ; le choix de l’utilisateur revient.
fn revoke(state: &AppState, args: &Value) -> AppResult<Value> {
    let module: String = arg(args, "module")?;
    set_consent(state, &module, None)?;
    Ok(json!({ "consented": null }))
}

/// `moduleAgent.set` : le créateur impose (ou retire) l’agent du module, depuis la page de création. C’est son
/// geste, sur ce poste : l’autorisation qu’il choisit vaut accord. Un module importé, en lecture seule, refuse.
fn set(state: &AppState, args: &Value) -> AppResult<Value> {
    let module: String = arg(args, "module")?;
    let agent: ModuleAgent = serde_json::from_value(args.get("agent").cloned().unwrap_or(Value::Null))
        .map_err(|error| AppError::new(format!("`agent` invalide : {error}")))?;
    let space = state.space()?;
    let mut manifest = space.module(&module)?;
    if manifest.read_only() {
        return Err(AppError::new(format!(
            "Le module « {} » vient d’un marketplace : son agent se règle chez son auteur.",
            manifest.name
        )));
    }
    manifest.agent = agent;
    if let Some(problem) = problems(&manifest).into_iter().next() {
        return Err(AppError::new(problem));
    }
    space.write_module(&manifest)?;
    set_consent(state, &module, manifest.agent.autonomy.as_deref())?;
    Ok(json!({ "agent": manifest.agent, "consented": manifest.agent.autonomy }))
}

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    match command {
        "moduleAgent.status" => Some(status(state, args)),
        "moduleAgent.consent" => Some(consent(state, args)),
        "moduleAgent.revoke" => Some(revoke(state, args)),
        "moduleAgent.set" => Some(set(state, args)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module_with(state: &AppState, id: &str, agent: ModuleAgent) -> ModuleManifest {
        let manifest =
            ModuleManifest { id: id.into(), name: id.into(), version: "1.0.0".into(), agent, ..Default::default() };
        state.space().unwrap().write_module(&manifest).unwrap();
        state.space().unwrap().module(id).unwrap()
    }

    fn forcing(autonomy: &str) -> ModuleAgent {
        ModuleAgent { autonomy: Some(autonomy.into()), ..Default::default() }
    }

    #[test]
    fn a_forced_autonomy_restricts_freely() {
        let (state, _dir) = crate::clients::testing::test_state();
        let module = module_with(&state, &crate::clients::testing::unique("strict"), forcing("strict"));
        assert_eq!(autonomy(&state, &module, Autonomy::Ask), Autonomy::Strict);
        assert_eq!(autonomy(&state, &module, Autonomy::Auto), Autonomy::Strict);
    }

    /// `module.json` est modifiable par l’agent : il n’élargit rien seul. Avec l’accord de l’utilisateur, il élargit.
    #[test]
    fn a_forced_widening_needs_the_user_consent() {
        let (state, _dir) = crate::clients::testing::test_state();
        let id = crate::clients::testing::unique("large");
        let module = module_with(&state, &id, forcing("ask"));
        assert_eq!(autonomy(&state, &module, Autonomy::Strict), Autonomy::Strict, "sans accord, rien n’est élargi");
        consent(&state, &json!({ "module": id })).unwrap();
        assert_eq!(autonomy(&state, &module, Autonomy::Strict), Autonomy::Ask, "avec l’accord, il élargit");
        // L’accord vaut pour cette valeur : un module qui élargit davantage redemande.
        let module = module_with(&state, &id, forcing("workspace"));
        assert_eq!(autonomy(&state, &module, Autonomy::Strict), Autonomy::Strict);
        revoke(&state, &json!({ "module": id })).unwrap();
        assert_eq!(consented(&state, &id), None);
    }

    #[test]
    fn auto_is_never_imposed() {
        let (state, _dir) = crate::clients::testing::test_state();
        let id = crate::clients::testing::unique("auto");
        let module = module_with(&state, &id, forcing("auto"));
        assert!(problems(&module)[0].contains("« auto » refusé"));
        assert_eq!(autonomy(&state, &module, Autonomy::Strict), Autonomy::Strict);
        assert!(consent(&state, &json!({ "module": id })).is_err(), "rien à accepter");
        assert_eq!(autonomy(&state, &module, Autonomy::Strict), Autonomy::Strict);
    }

    #[test]
    fn the_forced_model_replaces_the_requested_one() {
        let (state, _dir) = crate::clients::testing::test_state();
        let id = crate::clients::testing::unique("modele");
        let agent = ModuleAgent {
            provider: Some("codex".into()),
            model: Some("gpt-5".into()),
            effort: Some("high".into()),
            ..Default::default()
        };
        module_with(&state, &id, agent);
        let (mut provider, mut model, mut effort, mut level) =
            (Provider::Claude, Some("opus".to_string()), Some("low".to_string()), Autonomy::Ask);
        apply(&state, &id, &mut provider, &mut model, &mut effort, &mut level).unwrap();
        assert_eq!(provider, Provider::Codex);
        assert_eq!(model.as_deref(), Some("gpt-5"));
        assert_eq!(effort.as_deref(), Some("high"));
        assert_eq!(level, Autonomy::Ask, "rien d’imposé : l’autorisation demandée reste");
    }

    /// Le créateur impose depuis la page de création : c’est son accord. Un `auto` écrit là est refusé, rien n’est écrit.
    #[test]
    fn the_creator_sets_the_agent_and_its_consent() {
        let (state, _dir) = crate::clients::testing::test_state();
        let id = crate::clients::testing::unique("createur");
        module_with(&state, &id, ModuleAgent::default());
        set(&state, &json!({ "module": id, "agent": { "autonomy": "ask", "provider": "claude", "effort": "high" } }))
            .unwrap();
        let module = state.space().unwrap().module(&id).unwrap();
        assert_eq!(module.agent.effort.as_deref(), Some("high"));
        assert_eq!(autonomy(&state, &module, Autonomy::Strict), Autonomy::Ask);
        assert!(set(&state, &json!({ "module": id, "agent": { "autonomy": "auto" } })).is_err());
        assert_eq!(state.space().unwrap().module(&id).unwrap().agent.autonomy.as_deref(), Some("ask"));
        set(&state, &json!({ "module": id, "agent": {} })).unwrap();
        assert!(state.space().unwrap().module(&id).unwrap().agent.is_empty());
        assert_eq!(consented(&state, &id), None);
    }

    #[test]
    fn a_malformed_agent_is_reported() {
        let manifest = ModuleManifest {
            agent: ModuleAgent { autonomy: Some("tout".into()), model: Some("x".into()), ..Default::default() },
            ..Default::default()
        };
        let found = problems(&manifest);
        assert_eq!(found.len(), 2, "{found:?}");
    }

    /// `agentModules.bind` rend les réglages que la session prendra : un élargissement sans accord attend.
    #[tokio::test(flavor = "multi_thread")]
    async fn binding_a_conversation_applies_the_module_agent_and_waits_for_consent() {
        let (state, _dir) = crate::clients::testing::test_state();
        let menu = crate::space::PlaceTarget::Menu { label: "Large".into(), icon: None, color: None, hidden_by_default: false };
        let page = state.space().unwrap().place_page("Large", None, "", &menu, None).unwrap();
        let mut manifest = state.space().unwrap().module(&page.module).unwrap();
        manifest.agent = ModuleAgent {
            autonomy: Some("ask".into()),
            provider: Some("codex".into()),
            model: Some("gpt-5".into()),
            ..Default::default()
        };
        state.space().unwrap().write_module(&manifest).unwrap();
        let args = json!({ "conversation": "c1", "module": page.module, "provider": "claude", "model": "opus", "autonomy": "strict" });
        let bound = crate::clients::testing::invoke(&state, "agentModules.bind", args.clone()).await.unwrap();
        let agent = &bound["agent"];
        assert_eq!(agent["provider"], json!("codex"), "{bound}");
        assert_eq!(agent["model"], json!("gpt-5"), "{bound}");
        assert_eq!(agent["autonomy"], json!("strict"), "sans accord, l’élargissement n’est pas pris : {bound}");
        assert_eq!(agent["awaiting"], json!("ask"), "{bound}");
        set_consent(&state, &page.module, Some("ask")).unwrap();
        let bound = crate::clients::testing::invoke(&state, "agentModules.bind", args).await.unwrap();
        assert_eq!(bound["agent"]["autonomy"], json!("ask"), "{bound}");
        assert_eq!(bound["agent"]["awaiting"], Value::Null, "{bound}");
    }
}
