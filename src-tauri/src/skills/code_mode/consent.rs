//! Écritures en « Accord à chaque action » : la carte, et l’accord gardé pour la conversation.

use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;
use crate::skills::adapters::grant_store;
use crate::skills::api::{APPROVAL_WAIT, AgentDesk, Allow, Choice};
use crate::space::api::ResolvedFunction;
use serde_json::Value;
use std::time::Duration;
use super::execution::Run;
use tokio::time::Instant;

pub(super) fn granted(state: &AppState, conversation: &str, reference: &str) -> bool {
    grant_store::open(state).map(|db| grant_store::granted(&db, conversation, reference)).unwrap_or(false)
}

pub(super) async fn ask_user(state: &AppState, conversation: &str, reference: &str, description: &str, input: &Value) -> Option<String> {
    let mut shown = serde_json::to_string_pretty(input).unwrap_or_default();
    if shown.chars().count() > 1500 {
        shown = shown.chars().take(1500).collect::<String>() + "\n…";
    }
    let description = if description.is_empty() { String::new() } else { format!("{description}\n") };
    const CHOICES: [Choice; 3] = [
        Choice { id: "once", label: "Autoriser", allow: Allow::Once },
        Choice { id: "conversation", label: "Autoriser pour cette conversation", allow: Allow::Always },
        Choice { id: "deny", label: "Refuser", allow: Allow::Deny },
    ];
    state.port::<dyn AgentDesk>().ask(state, conversation, &format!("Écrire avec {reference}"), &format!("{description}Entrée :\n{shown}"), &CHOICES, APPROVAL_WAIT).await
}

/// Pourquoi une écriture passe sans carte d’accord ; `None` : la carte part. Seul « Accord à chaque action » (`asks`) en
/// montre une, sauf accord déjà donné pour la conversation (« Toujours ici »). La fiche d’un agent n’y change rien (AP-95).
pub(super) fn write_without_card(asks: bool, granted: bool) -> Option<String> {
    if !asks {
        return Some(format!("Écriture : {}", crate::skills::api::FREE_REASON));
    }
    granted.then(|| "Écriture : accord de l’utilisateur pour cette conversation".to_string())
}

/// Une écriture dans une conversation ouverte par l’utilisateur : libre, sauf en « Accord à chaque action » (accordée pour
/// la conversation, ou demandée par une carte). Le temps d’attente repousse l’échéance de l’exécution.
pub(super) async fn approve_write(state: &AppState, run: &Run, function: &ResolvedFunction, input: &Value) -> AppResult<()> {
    approve(state, &run.conversation, &function.reference, &function.description, input, Some(run)).await
}

/// La même règle d’accord pour une écriture qu’un agent lance hors de Code Mode (tâche de fond, AP-14).
pub(crate) async fn approve_reference(state: &AppState, conversation: &str, reference: &str, description: &str, input: &Value) -> AppResult<()> {
    approve(state, conversation, reference, description, input, None).await
}

pub(super) async fn approve(state: &AppState, conversation: &str, reference: &str, description: &str, input: &Value, run: Option<&Run>) -> AppResult<()> {
    let approvals = state.port::<dyn AgentDesk>();
    let asks = approvals.strict(state, conversation);
    if let Some(reason) = write_without_card(asks, granted(state, conversation, reference)) {
        approvals.record(state, conversation, reference, &reason);
        return Ok(());
    }
    let started = Instant::now();
    // Pendant l’attente, l’échéance recule d’autant : la carte a tout son temps, le calcul garde ses 60 s.
    let before = run.map(Run::deadline_at);
    if let (Some(run), Some(before)) = (run, before) {
        run.set_deadline(before + APPROVAL_WAIT + Duration::from_secs(5));
    }
    let answer = ask_user(state, conversation, reference, description, input).await;
    if let (Some(run), Some(before)) = (run, before) {
        run.set_deadline(before + started.elapsed());
    }
    match answer.as_deref() {
        Some("once") => {
            approvals.record(state, conversation, reference, "Écriture : accord de l’utilisateur (une fois)");
            Ok(())
        }
        Some("conversation") => {
            approvals.record(state, conversation, reference, "Écriture : accord de l’utilisateur pour cette conversation");
            grant_store::grant(&*grant_store::open(state)?, conversation, reference, &chrono::Utc::now().to_rfc3339())?;
            Ok(())
        }
        Some(_) => Err(AppError::new(format!(
            "L’utilisateur a refusé l’écriture « {} » : rien n’a été écrit.",
            reference
        ))),
        None => Err(AppError::new(format!(
            "Pas de réponse à la demande d’accord pour « {} » : rien n’a été écrit. Le dire à l’utilisateur.",
            reference
        ))),
    }
}
