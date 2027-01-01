//! La suite telle qu’elle est gardée avec la réunion, et son entrée dans la mémoire.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::adapters::store;
use super::api::Proposal;
use super::stored::not_found;
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;
use crate::kernel::Base;
use crate::memory::api::Keeping;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    #[default]
    Pending,
    Ready,
    Failed,
}

/// Ce qui se garde avec la réunion.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Followup {
    pub status: Status,
    pub tries: u32,
    pub proposals: Vec<Proposal>,
    /// L’entrée de la mémoire, relative à son dossier.
    pub memory: Option<String>,
}

pub use super::adapters::store::set_titled;

pub fn load(db: &Base, id: &str) -> AppResult<Option<Followup>> {
    let text = store::followup_text(db, id)?;
    Ok(text.ok_or_else(not_found)?.and_then(|text| serde_json::from_str(&text).ok()))
}

pub(super) fn save(db: &Base, id: &str, followup: &Followup) -> AppResult<()> {
    store::set_followup(db, id, &serde_json::to_string(followup)?)
}

/// Ajoute à `meetings.get` l’état de la suite et ses propositions.
pub(super) fn show(db: &Base, id: &str, meeting: &mut Value) -> AppResult<()> {
    if let Some(followup) = load(db, id)? {
        meeting["followup"] = json!(followup.status);
        meeting["proposals"] = json!(followup.proposals);
    }
    Ok(())
}

/// La réunion est effacée : son entrée de la mémoire aussi.
pub(super) fn forget(state: &AppState, memory: Option<String>) {
    if let Some(path) = memory {
        if let Err(error) = state.port::<dyn Keeping>().forget_entry(state, &path) {
            log::warn!("Mémoire : réunion effacée, entrée gardée ({})", error.message);
        }
    }
}
