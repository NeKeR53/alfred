//! Ce qu’un passage écrit au Journal de l’espace.

use crate::kernel::state::AppState;
use serde_json::{Value, json};

/// Sortie gardée au Journal pour un passage, en caractères.
const OUTPUT_KEPT: usize = 4000;

/// Une ligne au journal d’exécution de l’espace.
pub(super) fn log_line(state: &AppState, kind: &str, subject: &str, ok: bool, duration_ms: Option<u64>, summary: &str, detail: Option<&Value>) {
    state.port::<dyn crate::functions::api::Functions>().record(state, crate::functions::api::Line { kind, subject, ok, duration_ms, summary, detail });
}

/// Sortie gardée au Journal : entière si elle est courte, sinon son début.
pub(super) fn kept_output(output: &Value) -> Value {
    let text = output.to_string();
    if text.chars().count() <= OUTPUT_KEPT {
        output.clone()
    } else {
        json!({ "truncated": true, "preview": text.chars().take(OUTPUT_KEPT).collect::<String>() })
    }
}
