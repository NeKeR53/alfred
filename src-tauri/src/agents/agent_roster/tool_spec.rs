//! La description d’un outil des agents.

use serde_json::{json, Value};

/// Les outils des agents forment un groupe : une seule ligne dans l’aide courte de la CLI (`alfred help`).
pub(super) fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({ "name": name, "description": description, "group": "agents",
            "inputSchema": { "type": "object", "properties": properties, "required": required } })
}
