//! Le modèle local d’une capacité : est-il prêt, où en est-il, comment il s’appelle.

use serde_json::{json, Value};

use super::capability::local_engine;
use crate::ai::api::Capability;
use crate::ai::decisions::model_status;
use crate::ai::wanted::read_wanted;
use crate::kernel::state::AppState;

/// Le modèle local de la capacité est-il installé et prêt ?
pub fn local_ready(state: &AppState, capability: Capability) -> bool {
    match capability {
        Capability::Decisions => model_status(state)["status"] == "ready",
        _ => local_engine(state, capability).is_some_and(|engine| engine.ready(state, capability)),
    }
}

/// État local d’une capacité : le modèle téléchargé par Alfred, s’il en a un.
pub(super) fn local_status(state: &AppState, capability: Capability) -> Value {
    let model = match capability {
        Capability::Decisions => Some(model_status(state)),
        _ => local_engine(state, capability).and_then(|engine| engine.status(state, capability)),
    };
    json!({
        "available": capability.has_local(),
        "ready": local_ready(state, capability),
        "status": model.as_ref().map(|model| model["status"].clone()).unwrap_or(Value::Null),
        "sizeMb": model.as_ref().map(|model| model["sizeMb"].clone()).unwrap_or(Value::Null),
        "model": model.as_ref().map(|model| model["model"].clone()).unwrap_or(Value::Null),
    })
}

/// Le nom du modèle local d’une fonctionnalité (celui choisi, même s’il manque encore), pour le dire à l’écran.
pub fn local_model_label(state: &AppState, capability: Capability) -> Option<String> {
    let wanted = read_wanted(state, capability);
    match local_engine(state, capability) {
        Some(engine) => engine.model_name(state, capability, wanted.as_deref()),
        None => local_status(state, capability)["model"].as_str().map(str::to_string),
    }
}
