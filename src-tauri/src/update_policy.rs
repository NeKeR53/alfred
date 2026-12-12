//! Politique de mise à jour des modules et des skills APM : « Bloquée », « Manuelle » ou « Automatique ».
//!
//! - Chaque marketplace a la sienne, valeur par défaut de ses éléments : réglage d’Alfred (`updatePolicies`), comme
//!   la liste des marketplaces. Sans réglage : « Manuelle ».
//! - Un module ou un skill peut avoir la sienne, qui passe avant : réglage de l’espace, dans `.alfred/` (jamais
//!   commité). Pour un module, « Bloquée » est son drapeau « figé » d’`alfred.lock.json` : une seule vérité.
//! - Bloquée : rien n’est appliqué ; une version plus récente est seulement signalée. Manuelle : la mise à jour est
//!   signalée et s’applique à la main. Automatique : elle s’applique dès qu’elle est trouvée (à l’ouverture de
//!   l’espace, puis chaque jour), sauf si une fonction est ajoutée ou change : Alfred la signale et attend l’accord.
//!   Un élément modifié sur place n’est jamais écrasé, quelle que soit la politique.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::{arg, opt_arg, AppError, AppResult};
use crate::space::Space;
use crate::state::AppState;

const SETTING: &str = "updatePolicies";
const SPACE_FILE: &str = "update-policy.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Policy {
    /// Ordre : la plus stricte d’abord (un paquet APM prend la plus stricte de ses skills).
    Blocked,
    Manual,
    Auto,
}

/// Politiques propres aux éléments d’un espace (modules : seulement manuelle ou automatique, « bloquée » étant le
/// drapeau « figé »).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SpacePolicies {
    pub modules: BTreeMap<String, Policy>,
    pub skills: BTreeMap<String, Policy>,
}

/// Clé du réglage d’un marketplace : `modules:<id>` (marketplace Alfred) ou `skills:<nom>` (marketplace APM).
pub fn marketplace_key(kind: &str, id: &str) -> String {
    format!("{kind}:{id}")
}

fn read_marketplaces(state: &AppState) -> AppResult<BTreeMap<String, Policy>> {
    let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
    match crate::app_db::get_setting(&db, SETTING)? {
        None | Some(Value::Null) => Ok(BTreeMap::new()),
        Some(value) => serde_json::from_value(value)
            .map_err(|error| AppError::new(format!("Les politiques de mise à jour sont illisibles : {error}"))),
    }
}

fn write_marketplaces(state: &AppState, policies: &BTreeMap<String, Policy>) -> AppResult<()> {
    let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
    crate::app_db::set_setting(&db, SETTING, &serde_json::to_value(policies)?)
}

fn space_path(space: &Space) -> PathBuf {
    space.local_dir().join(SPACE_FILE)
}

pub fn read_space(space: &Space) -> SpacePolicies {
    fs::read_to_string(space_path(space)).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

fn write_space(space: &Space, policies: &SpacePolicies) -> AppResult<()> {
    fs::create_dir_all(space.local_dir())?;
    fs::write(space_path(space), serde_json::to_string_pretty(policies)?)?;
    Ok(())
}

/// Politique d’un marketplace (Manuelle sans réglage, ou sans marketplace connu).
pub fn of_marketplace(state: &AppState, kind: &str, id: Option<&str>) -> Policy {
    id.and_then(|id| read_marketplaces(state).ok()?.get(&marketplace_key(kind, id)).copied()).unwrap_or(Policy::Manual)
}

/// Politique d’un module installé depuis un marketplace : figé, sinon la sienne, sinon celle de son marketplace.
pub fn of_module(state: &AppState, space: &Space, module: &str, pinned: bool, marketplace: Option<&str>) -> Policy {
    if pinned {
        return Policy::Blocked;
    }
    read_space(space).modules.get(module).copied().unwrap_or_else(|| of_marketplace(state, "modules", marketplace))
}

/// Politique d’un skill APM : la sienne, sinon celle du marketplace APM d’où il vient.
pub fn of_skill(state: &AppState, space: &Space, skill: &str, marketplace: Option<&str>) -> Policy {
    read_space(space).skills.get(skill).copied().unwrap_or_else(|| of_marketplace(state, "skills", marketplace))
}

/// Un module au moins peut-il se mettre à jour seul ? Sinon, aucune vérification en arrière-plan.
pub fn any_auto_module(state: &AppState, space: &Space) -> bool {
    read_marketplaces(state).is_ok_and(|policies| policies.iter().any(|(key, policy)| key.starts_with("modules:") && *policy == Policy::Auto))
        || read_space(space).modules.values().any(|policy| *policy == Policy::Auto)
}

/// Après un retour à la version d’avant : un élément en Automatique passe en Manuelle, sinon la version écartée
/// reviendrait à la vérification suivante.
pub fn hold_after_rollback(space: &Space, kind: &str, id: &str, current: Policy) -> AppResult<()> {
    if current != Policy::Auto {
        return Ok(());
    }
    let mut policies = read_space(space);
    let map = if kind == "modules" { &mut policies.modules } else { &mut policies.skills };
    map.insert(id.to_string(), Policy::Manual);
    write_space(space, &policies)
}

/// Tout ce que l’interface affiche : politiques des marketplaces et politiques propres des éléments (modules figés
/// compris, en « blocked »).
fn get(state: &AppState) -> AppResult<Value> {
    let marketplaces = read_marketplaces(state)?;
    let Some(space) = state.try_space() else {
        return Ok(json!({ "marketplaces": marketplaces, "modules": {}, "skills": {} }));
    };
    let mut policies = read_space(&space);
    for module_id in space.module_ids() {
        let pinned = space.module(&module_id).ok().and_then(|manifest| manifest.origin).is_some_and(|origin| origin.pinned && !origin.detached);
        if pinned {
            policies.modules.insert(module_id, Policy::Blocked);
        }
    }
    Ok(json!({ "marketplaces": marketplaces, "modules": policies.modules, "skills": policies.skills }))
}

/// Change une politique. `policy` absent : un élément reprend celle de son marketplace ; un marketplace revient à
/// « Manuelle ».
fn set(state: &Arc<AppState>, scope: &str, id: &str, kind: Option<&str>, policy: Option<Policy>) -> AppResult<Value> {
    match scope {
        "marketplace" => {
            let kind = kind.filter(|kind| matches!(*kind, "modules" | "skills")).ok_or_else(|| AppError::new("Type de marketplace inconnu."))?;
            let mut policies = read_marketplaces(state)?;
            match policy {
                Some(policy) => policies.insert(marketplace_key(kind, id), policy),
                None => policies.remove(&marketplace_key(kind, id)),
            };
            write_marketplaces(state, &policies)?;
        }
        "skill" => {
            let space = state.space()?;
            let mut policies = read_space(&space);
            match policy {
                Some(policy) => policies.skills.insert(id.to_string(), policy),
                None => policies.skills.remove(id),
            };
            write_space(&space, &policies)?;
        }
        "module" => {
            let space = state.space()?;
            crate::marketplace::set_pinned(state, &space, id, policy == Some(Policy::Blocked))?;
            let mut policies = read_space(&space);
            match policy {
                Some(Policy::Blocked) | None => policies.modules.remove(id),
                Some(policy) => policies.modules.insert(id.to_string(), policy),
            };
            write_space(&space, &policies)?;
        }
        _ => return Err(AppError::new(format!("Portée inconnue : {scope}"))),
    }
    if scope == "skill" || (scope == "marketplace" && kind == Some("skills")) {
        // La plage suivie par chaque paquet APM suit sa politique (Bloquée : la version exacte).
        if let Ok(space) = state.space() {
            if let Err(error) = crate::skills_apm::retarget(state, &space) {
                log::warn!("plages des skills APM non réécrites : {}", error.message);
            }
        }
    }
    state.emit(CHANGED, Value::Null);
    get(state)
}

/// Événement : une politique a changé.
pub const CHANGED: &str = "updatePolicy:changed";

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if !command.starts_with("updatePolicy.") {
        return None;
    }
    let (state, command, args) = (state.clone(), command.to_string(), args.clone());
    let outcome = tokio::task::spawn_blocking(move || match command.as_str() {
        "updatePolicy.get" => get(&state),
        "updatePolicy.set" => set(
            &state,
            &arg::<String>(&args, "scope")?,
            &arg::<String>(&args, "id")?,
            opt_arg::<String>(&args, "kind")?.as_deref(),
            opt_arg::<Policy>(&args, "policy")?,
        ),
        _ => Err(AppError::new(format!("Commande inconnue : {command}"))),
    })
    .await;
    Some(outcome.unwrap_or_else(|_| Err(AppError::new("La politique de mise à jour n’a pas pu être lue."))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clients::testing::{invoke, test_state};

    #[tokio::test(flavor = "multi_thread")]
    async fn an_element_inherits_its_marketplace_policy_unless_it_has_its_own() {
        let (state, _dir) = test_state();
        let space = state.space().unwrap();
        // Rien de réglé : Manuelle.
        assert_eq!(of_skill(&state, &space, "pdf", Some("anthropic")), Policy::Manual);
        assert_eq!(of_module(&state, &space, "notes", false, Some("equipe")), Policy::Manual);

        invoke(&state, "updatePolicy.set", json!({ "scope": "marketplace", "kind": "skills", "id": "anthropic", "policy": "auto" })).await.unwrap();
        invoke(&state, "updatePolicy.set", json!({ "scope": "marketplace", "kind": "modules", "id": "equipe", "policy": "blocked" })).await.unwrap();
        assert_eq!(of_skill(&state, &space, "pdf", Some("anthropic")), Policy::Auto, "hérite du marketplace");
        assert_eq!(of_skill(&state, &space, "pdf", Some("autre")), Policy::Manual);
        assert_eq!(of_module(&state, &space, "notes", false, Some("equipe")), Policy::Blocked);
        // Les deux types de marketplace ne se mélangent pas.
        assert_eq!(of_skill(&state, &space, "pdf", Some("equipe")), Policy::Manual);

        // Sa politique passe avant celle du marketplace ; l’enlever revient à « Comme le marketplace ».
        invoke(&state, "updatePolicy.set", json!({ "scope": "skill", "id": "pdf", "policy": "blocked" })).await.unwrap();
        assert_eq!(of_skill(&state, &space, "pdf", Some("anthropic")), Policy::Blocked);
        let shown = invoke(&state, "updatePolicy.get", json!({})).await.unwrap();
        assert_eq!(shown["marketplaces"]["skills:anthropic"], "auto", "{shown}");
        assert_eq!(shown["skills"]["pdf"], "blocked");
        invoke(&state, "updatePolicy.set", json!({ "scope": "skill", "id": "pdf", "policy": null })).await.unwrap();
        assert_eq!(of_skill(&state, &space, "pdf", Some("anthropic")), Policy::Auto);

        // Un module figé est Bloqué, quoi que dise son marketplace.
        invoke(&state, "updatePolicy.set", json!({ "scope": "marketplace", "kind": "modules", "id": "equipe", "policy": "auto" })).await.unwrap();
        assert_eq!(of_module(&state, &space, "notes", true, Some("equipe")), Policy::Blocked);
        assert!(any_auto_module(&state, &space));
        assert!(invoke(&state, "updatePolicy.set", json!({ "scope": "marketplace", "kind": "autre", "id": "x", "policy": "auto" })).await.is_err());
    }
}
