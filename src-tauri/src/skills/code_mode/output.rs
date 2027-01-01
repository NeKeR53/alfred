//! La réponse du cadre, bornée, telle qu’elle est rendue à l’agent.

use crate::kernel::error::{AppError, AppResult};
use serde_json::{Value, json};

/// Taille maximale de la sortie rendue à l’agent (valeur rendue et console), en caractères.
pub(super) const MAX_OUTPUT: usize = 20_000;

/// Lignes de console gardées au plus.
const MAX_LOG_LINES: usize = 300;

/// Lignes de console gardées pour l’agent.
fn logs_of(answer: &Value) -> Vec<String> {
    let mut logs: Vec<String> = answer["logs"]
        .as_array()
        .into_iter()
        .flatten()
        .take(MAX_LOG_LINES)
        .map(|line| match line["level"].as_str() {
            Some("log") | None => line["text"].as_str().unwrap_or_default().to_string(),
            Some(level) => format!("[{level}] {}", line["text"].as_str().unwrap_or_default()),
        })
        .collect();
    if answer["logs"].as_array().is_some_and(|all| all.len() > MAX_LOG_LINES) {
        logs.push(format!("… console coupée à {MAX_LOG_LINES} lignes."));
    }
    logs
}

/// L’erreur du code, si le cadre en rapporte une.
pub(super) fn failure(answer: &Value, calls: &[String]) -> Option<AppError> {
    let error = answer.get("error").filter(|error| !error.is_null())?;
    let message = error["message"].as_str().unwrap_or("Le code a échoué.");
    Some(AppError::with_detail(format!("Le code a échoué : {message}"), json!({ "logs": logs_of(answer), "calls": calls, "stack": error["stack"] })))
}

/// Réponse du cadre `{ output, logs, error }` : la sortie rendue à l’agent, bornée.
pub(super) fn shape(answer: Value, calls: &[String], ms: u64) -> AppResult<Value> {
    if let Some(error) = failure(&answer, calls) {
        return Err(error);
    }
    let logs = logs_of(&answer);
    let result = answer.get("output").cloned().unwrap_or(Value::Null);
    let launches = result.get("launch").is_some_and(|launch| !launch.is_null());
    let mut shown = json!({ "result": result, "logs": logs, "calls": calls.len(), "ms": ms });
    if launches {
        shown["hint"] = json!("Essai : l’agent part seulement dans une automatisation.");
    }
    let size = serde_json::to_string(&shown).map(|text| text.chars().count()).unwrap_or_default();
    if size > MAX_OUTPUT {
        let text = serde_json::to_string(&result).unwrap_or_default();
        let kept: String = text.chars().take(MAX_OUTPUT / 2).collect();
        shown["result"] = Value::String(kept);
        shown["truncated"] = json!(format!(
            "Sortie de {size} caractères coupée (limite {MAX_OUTPUT}) : rends moins (slice, champs choisis, totaux)."
        ));
        let mut length = 0;
        let logs: Vec<String> = logs.into_iter().take_while(|line| { length += line.len(); length < MAX_OUTPUT / 4 }).collect();
        shown["logs"] = json!(logs);
    }
    Ok(shown)
}
