//! Les mises à jour qui s’appliquent seules.

use super::adapters::auto_store;
use std::path::PathBuf;
use std::sync::Arc;
use serde_json::Value;
use serde_json::json;
use crate::kernel::error::AppResult;
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use crate::marketplace::update_policy;
use super::locking::{FreeClones, HELD, OPERATIONS, hold};
use super::placement::journal;
use super::sources::refresh;
use super::updates::{Wanted, update_one, updates};

pub(super) fn read_auto(space: &Space) -> Value {
    auto_store::text(space).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or(Value::Null)
}

pub(super) fn now_seconds() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|elapsed| elapsed.as_secs()).unwrap_or(0)
}

/// Vérifie les marketplaces (un injoignable garde son erreur, les autres sont lus), puis applique les mises à jour
/// des modules en Automatique : sans fonction nouvelle ni changée, sans modification sur place. Le reste attend :
/// l’accord (`waiting`), ou la main de l’utilisateur. Chaque mise à jour appliquée est au journal, et sa version
/// d’avant est gardée. Hors du fil asynchrone : prend les verrous des opérations.
pub(crate) fn auto_update(state: &AppState) -> AppResult<Value> {
    let _operations = OPERATIONS.blocking_lock();
    let space = state.space()?;
    refresh(state, None)?;
    let guard = hold();
    HELD.with(|held| *held.borrow_mut() = Some(guard));
    let _release = FreeClones;
    let (mut applied, mut waiting, mut failed) = (Vec::new(), Vec::new(), Vec::new());
    for entry in updates(state)?.as_array().cloned().unwrap_or_default() {
        let (Some(module), Some(version)) = (entry["module"].as_str(), entry["available"].as_str()) else { continue };
        let modified = entry["locallyModified"] == json!(true) || entry["edited"] == json!(true);
        if entry["policy"] != json!(update_policy::Policy::Auto) || !entry["blocked"].is_null() || modified {
            continue;
        }
        let brief = json!({ "module": module, "name": entry["name"], "from": entry["current"], "to": version });
        if entry["approval"].as_array().is_some_and(|reasons| !reasons.is_empty()) {
            let mut item = brief;
            item["approval"] = entry["approval"].clone();
            waiting.push(item);
            continue;
        }
        let wanted = Wanted { replace: false, version: Some(version.to_string()), fetch: false };
        match update_one(state, &space, module, &wanted) {
            Ok(result) => applied.push(result),
            Err(error) => {
                journal(state, &space, module, &crate::kernel::i18n::fr(format!("Mise à jour automatique impossible : {}", error.message)));
                failed.push(json!({ "module": module, "name": entry["name"], "message": error.message }));
            }
        }
    }
    for item in &waiting {
        let module = item["module"].as_str().unwrap_or_default();
        let known = read_auto(&space)["waiting"].as_array().is_some_and(|list| list.iter().any(|old| old["module"] == module && old["to"] == item["to"]));
        if !known {
            let reasons = item["approval"].to_string();
            journal(state, &space, module, &crate::kernel::i18n::fr(format!("Mise à jour automatique en attente de votre accord : {reasons}")));
        }
    }
    let saved = json!({ "applied": applied, "waiting": waiting, "failed": failed, "checkedAt": now_seconds() });
    auto_store::write(&space, &serde_json::to_string_pretty(&saved)?)?;
    if !applied.is_empty() {
        state.emit("space:changed", Value::Null);
    }
    Ok(saved)
}

/// À l’ouverture de l’espace, puis une fois par jour : les mises à jour automatiques des modules, en arrière-plan.
pub fn auto_update_in_background(state: &Arc<AppState>, space: &Space) {
    static WATCHED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
    let root = space.root.clone();
    {
        let mut watched = WATCHED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if watched.contains(&root) {
            return;
        }
        watched.push(root.clone());
    }
    let (state, space) = (state.clone(), space.clone());
    std::thread::spawn(move || loop {
        if state.space().ok().map(|open| open.root) != Some(root.clone()) {
            WATCHED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).retain(|watched| watched != &root);
            return;
        }
        let due = read_auto(&space)["checkedAt"].as_u64().is_none_or(|at| now_seconds().saturating_sub(at) >= 86_400);
        if due && update_policy::any_auto_module(&space) {
            if let Err(error) = auto_update(&state) {
                log::warn!("mises à jour automatiques des modules : {}", error.message);
            }
        }
        std::thread::sleep(std::time::Duration::from_secs(3600));
    });
}
