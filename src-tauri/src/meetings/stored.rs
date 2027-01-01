//! La réunion dans la base : ce qu’on en lit, et l’identité d’une réunion nouvelle.

use std::sync::Arc;

use serde_json::Value;

use super::adapters::store;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

#[track_caller]
pub(super) fn db(state: &AppState) -> AppResult<crate::kernel::held::Guard<'_, crate::kernel::Base>> {
    state.app_db()
}

pub(super) fn not_found() -> AppError {
    AppError::new("Cette réunion n’existe plus.")
}

/// Une écriture qui n’a touché aucune ligne : la réunion n’existe plus.
pub(super) fn still_there(changed: bool) -> AppResult<()> {
    changed.then_some(()).ok_or_else(not_found)
}

/// La réunion telle que la page la lit.
pub(super) fn meeting_of(db: &crate::kernel::Base, id: &str) -> AppResult<Value> {
    store::get(db, id)?.ok_or_else(not_found)
}

pub(super) fn known_people(db: &crate::kernel::Base, id: &str) -> AppResult<Vec<String>> {
    store::people(db, id)?.ok_or_else(not_found)
}

pub(super) fn known_participants(db: &crate::kernel::Base, id: &str) -> AppResult<Option<usize>> {
    store::participants(db, id)?.ok_or_else(not_found)
}

/// L’empreinte d’un locuteur de la réunion, s’il en a une.
pub(super) fn voice_print(db: &crate::kernel::Base, id: &str, speaker: i64) -> AppResult<Option<Vec<f32>>> {
    store::speaker_embedding(db, id, speaker)?.ok_or_else(|| AppError::new("Ce locuteur n’existe pas dans la réunion."))
}

pub(super) fn valid_id(id: &str) -> AppResult<()> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(not_found());
    }
    Ok(())
}

pub(super) fn new_id() -> String {
    let now = chrono::Local::now();
    format!("{}-{}", now.format("%Y%m%d-%H%M%S"), &uuid::Uuid::new_v4().simple().to_string()[..6])
}

pub(super) fn default_title(prefix: &str) -> String {
    // Titre gardé tel quel : écrit dans la langue choisie au moment de l’enregistrement.
    crate::kernel::i18n::tr(&format!("{prefix} du {}", chrono::Local::now().format("%d/%m/%Y à %H:%M")))
}

/// Une lecture sur un fil bloquant : la base ne retient jamais le fil de l’interface.
pub(super) async fn blocking<T: Send + 'static>(state: &Arc<AppState>, work: impl FnOnce(&AppState) -> AppResult<T> + Send + 'static) -> AppResult<T> {
    let state = state.clone();
    tokio::task::spawn_blocking(move || work(&state)).await.map_err(|_| AppError::new("Réunions indisponibles."))?
}
