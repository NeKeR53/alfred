//! Les consignes d’une session écrites sur le disque : leur place, leur écriture, leur oubli.

use std::path::PathBuf;

use crate::agents::adapters::instruction_files;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

/// Consignes et historique rejoué donnés par l’interface. Garde-fou sur ce que le modèle relit à chaque tour : aucun
/// harnais ne les reçoit par sa ligne de commande (fichier pour Claude Code, protocole pour Codex et OpenCode).
/// L’interface borne l’historique à cette taille (`MAX_INSTRUCTIONS_BYTES` de `src/features/agent/model.ts`).
pub(super) const MAX_INSTRUCTIONS_BYTES: usize = 200_000;

pub fn prompt_file(state: &AppState, handle: &str) -> PathBuf {
    state.data_dir.join("consignes").join(format!("{handle}.md"))
}

/// Consignes du début de la session Claude Code d’une conversation ; supprimées avec la conversation.
pub(super) fn first_instructions_file(state: &AppState, conversation: &str) -> AppResult<PathBuf> {
    if conversation.is_empty() || !conversation.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(AppError::new("Identifiant de conversation invalide."));
    }
    Ok(state.data_dir.join("consignes").join("conversations").join(format!("{conversation}.md")))
}

/// La conversation est supprimée : ses consignes aussi.
pub fn forget_first_instructions(state: &AppState, conversation: &str) {
    if let Ok(path) = first_instructions_file(state, conversation) {
        instruction_files::forget(&path);
    }
}

pub fn write_prompt(state: &AppState, handle: &str, prompt: &str) -> AppResult<PathBuf> {
    let path = prompt_file(state, handle);
    instruction_files::keep(&path, prompt)?;
    Ok(path)
}

/// Réglages d’une session Claude Code (`--settings`), retirés avec elle.
pub fn write_settings(state: &AppState, handle: &str, settings: &str) -> AppResult<PathBuf> {
    let path = prompt_file(state, handle).with_extension("settings.json");
    instruction_files::keep(&path, settings)?;
    Ok(path)
}
