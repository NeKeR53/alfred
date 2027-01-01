//! Les échecs que l’utilisateur n’a pas encore vus (A-32).

use super::api::Responsible;
use crate::kernel::error::AppResult;
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use serde_json::{Value, json};
use std::collections::HashMap;
use super::adapters::store::{clear_unseen_failure, load_all, lock_db};
use super::owners::{Owners, owner_of, trigger_owners};

pub fn unseen_failures_of(state: &AppState, agents: &[Responsible]) -> HashMap<String, usize> {
    counted(state, &Owners::from_sheets(agents))
}

fn counted(state: &AppState, owners: &Owners) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    let Some(space) = state.try_space() else { return counts };
    let Ok(all) = lock_db(state).and_then(|db| load_all(&db, &space.key())) else { return counts };
    for automation in all.iter().filter(|automation| automation.unseen_failure) {
        *counts.entry(owner_of(automation, owners)).or_insert(0) += 1;
    }
    counts
}

/// L’utilisateur a vu les échecs : tous, ou ceux d’un responsable.
pub fn seen(state: &AppState, space: &Space, owner: Option<&str>) -> AppResult<Value> {
    let owners = trigger_owners(state);
    let db = lock_db(state)?;
    let key = space.key();
    let mut cleared = 0;
    for automation in load_all(&db, &key)?.iter().filter(|automation| automation.unseen_failure) {
        if owner.is_some_and(|owner| owner != owner_of(automation, &owners)) {
            continue;
        }
        cleared += clear_unseen_failure(&db, &key, &automation.id)?;
    }
    drop(db);
    if cleared > 0 {
        state.emit(crate::agents::api::CHANGED, Value::Null);
        state.emit("automations:changed", Value::Null);
    }
    Ok(json!({ "cleared": cleared }))
}
