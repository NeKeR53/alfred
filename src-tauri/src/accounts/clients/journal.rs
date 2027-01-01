//! La trace au journal d’une requête : qui, quoi, combien de temps.

use std::time::Instant;

use serde_json::{json, Value};

use super::{Call, Client};
use crate::kernel::app_db::{self, JournalEntry};
use crate::kernel::error::AppResult;
use crate::kernel::space::Space;
use crate::kernel::state::AppState;

/// Issue d’une requête pour le journal : le statut HTTP s’il y en a un, et le texte du résumé.
pub(crate) fn outcome_of(result: &AppResult<Value>) -> (Option<u64>, String) {
    match result {
        Ok(value) => match value.get("status").and_then(Value::as_u64) {
            Some(status) => (Some(status), status.to_string()),
            None => (None, crate::kernel::i18n::fr("échec").to_string()),
        },
        Err(error) => (None, crate::kernel::i18n::fr(format!("échec : {}", error.message))),
    }
}

/// Trace d’une requête au journal : qui, quoi, combien de temps. Ni paramètres, ni en-têtes, ni corps.
pub(crate) fn journal(
    state: &AppState,
    space: &Space,
    client: &Client,
    call: &Call,
    requester: (&str, &str),
    started: Instant,
    (status, outcome): (Option<u64>, String),
) {
    let duration = started.elapsed().as_millis() as u64;
    let path: String = call.path.split('?').next().unwrap_or_default().chars().take(200).collect();
    let path = if path.is_empty() { "/".to_string() } else { path };
    let verb = if call.handshake.is_some() { "WS" } else { call.method.as_str() };
    // À la lecture, chaque côté de « → » se traduit (`i18n`) : la requête reste telle quelle, son résultat change.
    let summary = format!("{verb} {path} → {outcome}");
    let detail =
        json!({ "requester": requester.1, "requesterKind": requester.0, "durationMs": duration, "status": status });
    let root = space.root.to_string_lossy();
    let entry = JournalEntry {
        space: &root,
        kind: "client",
        subject: &client.id,
        status: if status.is_some_and(|status| status < 400) { "ok" } else { "error" },
        duration_ms: Some(duration),
        summary: &summary,
        detail: Some(&detail),
    };
    if crate::kernel::listening_pass::hold(&entry) {
        return;
    }
    // Un journal indisponible ne fait pas échouer la requête qui, elle, a eu lieu.
    let recorded =
        state.app_db.lock().map_err(|_| ()).and_then(|db| app_db::record_journal(&db, &entry).map_err(|_| ()));
    if recorded.is_err() {
        log::warn!("journal indisponible pour la requête du client {}", client.id);
    }
}
