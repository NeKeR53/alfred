//! Méthodes du pont propres au code d’un module hors de toute page : `notify` et `log`.

use std::sync::Arc;

use serde_json::{json, Value};

use crate::accounts::api::Subject;
use crate::functions::run_journal::journal;
use crate::functions::sdk_grants::redact;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

const TONES: &[&str] = &["info", "success", "warning", "error"];

const LEVELS: &[&str] = &["info", "warning", "error"];

pub(super) fn text(params: &Value, field: &str, max: usize) -> Option<String> {
    let value = params.get(field)?.as_str()?.trim();
    (!value.is_empty()).then(|| redact(&value.chars().take(max).collect::<String>()))
}

/// Méthodes propres au code d’un module hors de toute page : `notify` et `log`. Les autres vont à `script_sdk`.
pub fn handle(state: &Arc<AppState>, subject: &Subject, method: &str, params: &Value) -> Option<AppResult<Value>> {
    match method {
        "notify" => Some(notify(state, subject, params)),
        "log" => Some(log(state, subject, params)),
        _ => None,
    }
}

pub(super) fn notify(state: &AppState, subject: &Subject, params: &Value) -> AppResult<Value> {
    let title = text(params, "title", 200).ok_or_else(|| AppError::new("Une notification a besoin d’un titre (`title`)."))?;
    let tone = params.get("tone").and_then(Value::as_str).unwrap_or("info");
    if !TONES.contains(&tone) {
        return Err(AppError::new("`tone` vaut « info », « success », « warning » ou « error »."));
    }
    // L’interface l’affiche comme une notification de la page (surimpression, cloche, système en arrière-plan).
    state.emit(
        "module:notify",
        json!({ "module": subject.module, "source": subject.reference, "title": title, "description": text(params, "description", 1000), "tone": tone }),
    );
    Ok(Value::Null)
}

pub(super) fn log(state: &AppState, subject: &Subject, params: &Value) -> AppResult<Value> {
    let message = text(params, "message", 2000).ok_or_else(|| AppError::new("Rien à écrire au journal (`message` vide)."))?;
    let level = params.get("level").and_then(Value::as_str).unwrap_or("info");
    if !LEVELS.contains(&level) {
        return Err(AppError::new("`level` vaut « info », « warning » ou « error »."));
    }
    let data = params.get("data").filter(|data| !data.is_null()).map(|data| redact(&data.to_string()));
    let data = data.and_then(|data| serde_json::from_str::<Value>(&data).ok());
    let detail = json!({ "level": level, "data": data });
    journal(state, "log", &subject.reference, level != "error", None, &message, Some(&detail));
    Ok(Value::Null)
}
