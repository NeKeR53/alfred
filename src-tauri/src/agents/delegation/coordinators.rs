//! Qui coordonne : marquer une coordinatrice, et dire de qui une conversation est le délégué.

use std::path::Path;

use serde_json::json;

use super::lineage::{passage_of, is_coordinator};
use crate::agents::adapters::delegation_store::open;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;
use crate::agents::adapters::delegation_store as store;
use crate::agents::adapters::folder_files as files;

/// Modes d’un délégué : ceux des agents de page.
pub(super) fn valid_mode(mode: &str) -> bool {
    matches!(mode, "complet" | "espace-de-travail")
}

/// Marque (ou démarque) une conversation coordinatrice. `cwd` est son dossier de travail : les dossiers des tâches
/// en sont des sous-dossiers, sauf dossier accordé au module. `max_mode` borne le mode de ses délégués.
pub fn set_coordinator(state: &AppState, conversation: &str, on: bool, cwd: &str, max_mode: &str) -> AppResult<()> {
    record_coordinator(state, conversation, on, cwd, max_mode, true)
}

pub(super) fn record_coordinator(state: &AppState, conversation: &str, on: bool, cwd: &str, max_mode: &str, marked: bool) -> AppResult<()> {
    let db = open(&state.space()?)?;
    if !on {
        store::forget_coordinator(&db, conversation)?;
        return Ok(());
    }
    if !valid_mode(max_mode) {
        return Err(AppError::new("Mode inconnu."));
    }
    if !files::is_folder(Path::new(cwd)) {
        return Err(AppError::new("Le dossier de la coordinatrice est introuvable."));
    }
    store::save_coordinator(&db, conversation, cwd, max_mode, marked)?;
    Ok(())
}

/// La conversation reçoit-elle les outils de délégation ? Oui, sauf une page que son module n’a pas lancée coordinatrice.
/// Un délégué et un passage d’automatisation délèguent aussi.
pub fn may_delegate(state: &AppState, conversation: &str) -> bool {
    if is_coordinator(state, conversation) {
        return true;
    }
    let scope = crate::kernel::conversation_scope::scope_of(state, conversation);
    (scope.is_none() || passage_of(scope.as_ref()).is_some()) && state.try_space().is_some()
}

/// Toute conversation ouverte par l’utilisateur devient coordinatrice à son premier `delegate`, sans qu’il la marque :
/// son dossier de travail, et des délégués dans son mode (« Ne jamais demander » : `complet`, sinon `espace-de-travail`).
pub(super) fn ensure_coordinator(state: &AppState, conversation: &str) -> AppResult<()> {
    if is_coordinator(state, conversation) {
        return Ok(());
    }
    let scope = crate::kernel::conversation_scope::scope_of(state, conversation);
    let passage = passage_of(scope.as_ref()).is_some();
    if scope.is_some() && !passage {
        return Err(AppError::new("Une conversation lancée par une page ne répartit le travail que si la page l’a lancée avec `coordinator: true`."));
    }
    let space = state.space()?;
    let cwd = crate::agents::session::cwd_of(state, conversation).unwrap_or_else(|| space.root.to_string_lossy().to_string());
    // Ses délégués prennent son mode, passage compris (AP-68 ; plafond du passage retiré le 2026-12-22).
    let max_mode = if crate::agents::consents::full(state, conversation) { "complet" } else { "espace-de-travail" };
    record_coordinator(state, conversation, true, &cwd, max_mode, false)?;
    state.emit("agent:coordinator", json!({ "conversation": conversation, "maxMode": max_mode }));
    Ok(())
}
