//! Ce que les skills annoncent : l’événement d’un changement et la ligne au journal de l’espace.

use crate::kernel::state::AppState;
use serde_json::Value;

/// Événement émis après un import, une activation ou un retrait.
pub const CHANGED: &str = "skills:changed";

/// Une ligne au journal de l’espace.
pub(crate) fn journal(state: &AppState, kind: &str, subject: &str, ok: bool, duration_ms: Option<u64>, summary: &str, detail: Option<&Value>) {
    state.port::<dyn crate::functions::api::Functions>().record(state, crate::functions::api::Line { kind, subject, ok, duration_ms, summary, detail });
}
