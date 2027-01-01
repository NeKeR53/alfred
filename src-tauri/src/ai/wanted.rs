//! Le modèle local que l’utilisateur a choisi pour une capacité, gardé tant qu’il manque.

use serde_json::{json, Value};

use crate::ai::api::Capability;
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

fn wanted_setting(capability: Capability) -> String {
    format!("ai.local.wanted.{}", capability.id())
}

pub(crate) fn read_wanted(state: &AppState, capability: Capability) -> Option<String> {
    let db = state.app_db.lock().ok()?;
    crate::kernel::app_db::get_setting(&db, &wanted_setting(capability)).ok().flatten().and_then(|value| value.as_str().map(str::to_string))
}

pub(crate) fn write_wanted(state: &AppState, capability: Capability, model: Option<&str>) -> AppResult<()> {
    let db = state.app_db()?;
    crate::kernel::app_db::set_setting(&db, &wanted_setting(capability), &model.map_or(Value::Null, |model| json!(model)))
}
