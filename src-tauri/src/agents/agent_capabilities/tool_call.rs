//! Comment un outil de capacité se décrit et appelle le cœur.

use std::sync::Arc;

use serde_json::{json, Value};

use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

pub(super) const GROUP: &str = "capacites";

pub(super) type Shared = Arc<AppState>;

pub(super) fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({ "name": name, "description": description, "group": GROUP,
            "inputSchema": { "type": "object", "properties": properties, "required": required, "additionalProperties": false } })
}

/// Une commande du cœur, celle que le SDK appelle déjà. Les tests remplacent l’enregistreur (micro et son du système).
pub(super) async fn core(state: &Shared, command: &str, args: Value) -> AppResult<Value> {
    #[cfg(test)]
    if let Some(answer) = super::tests::fake_core(state, command, &args).await {
        return answer;
    }
    state.port::<dyn crate::kernel::contracts::app::Commands>().command(state, command, args).await
}
