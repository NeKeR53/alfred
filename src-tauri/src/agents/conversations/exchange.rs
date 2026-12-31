//! Le dossier d’échange d’une conversation.

use std::path::PathBuf;

use crate::agents::adapters::conversation_files as files;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

/// Dossier d’échange d’une conversation : collages longs, images collées, fichiers déposés sans chemin.
pub(crate) fn exchange_dir(state: &AppState, conversation: &str) -> AppResult<PathBuf> {
    let dir = exchange_path(state, conversation)?;
    files::create_dir(&dir)?;
    Ok(dir)
}

/// Le dossier des échanges d’une conversation, sans le créer (pour le supprimer).
pub(super) fn exchange_path(state: &AppState, conversation: &str) -> AppResult<PathBuf> {
    if !conversation.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') || conversation.is_empty() {
        return Err(AppError::new("Identifiant de conversation invalide."));
    }
    Ok(state.data_dir.join("echanges").join(conversation))
}
