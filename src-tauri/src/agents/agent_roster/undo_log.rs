//! La fiche d’avant chaque modification, gardée pour l’annulation (`undo.rs`).

use serde::{Deserialize, Serialize};
use base64::Engine;
use super::icon::is_image;
use crate::memory::api::Choices;
use crate::agents::adapters::agent_images as images;
use super::card::{lock_db, find};
use crate::agents::api::Definition;
use crate::agents::api::scripts::agent_dir;
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;
use crate::kernel::space::Space;
use crate::agents::adapters::agent_undo_store as store;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Snapshot {
    pub(super) definition: Definition,
    pub(super) instructions: String,
    /// Image de la fiche (`icon.<ext>`) : son nom et son contenu en base64.
    pub(super) image: Option<(String, String)>,
    pub(super) folders: Vec<(String, bool)>,
    /// Les notes de l’agent entrent-elles dans la mémoire ?
    pub(super) noted: bool,
}

/// La fiche telle qu’elle est ; `None` : pas de fiche lisible.
pub(crate) fn snapshot(state: &AppState, id: &str) -> AppResult<Option<Snapshot>> {
    let Some(agent) = find(state, id)?.filter(|agent| !agent.built_in && agent.error.is_none()) else { return Ok(None) };
    let space = state.space()?;
    let image = agent.definition.icon.as_deref().filter(|icon| is_image(icon)).and_then(|name| {
        let content = images::kept(&agent_dir(&space, id), name)?;
        Some((name.to_string(), base64::engine::general_purpose::STANDARD.encode(content)))
    });
    Ok(Some(Snapshot {
        instructions: agent.instructions.trim_end().to_string(),
        definition: agent.definition,
        image,
        folders: crate::agents::agent_folders::list(state, id)?.into_iter().map(|folder| (folder.path, folder.writable)).collect(),
        noted: state.port::<dyn Choices>().noted(state, &super::memory_source(id))?,
    }))
}

/// Garde la fiche d’avant (`before`, pris avant d’écrire) si quelque chose a changé. Une nouvelle fiche n’a pas d’avant.
pub(crate) fn record(state: &AppState, id: &str, before: Option<Snapshot>) -> AppResult<()> {
    let (Some(before), Some(after)) = (before, snapshot(state, id)?) else { return Ok(()) };
    if before == after {
        return Ok(());
    }
    let space = state.space()?;
    let db = lock_db(state)?;
    store::keep(&db, &space.key(), id, &serde_json::to_string(&before)?, &serde_json::to_string(&after)?)
}

/// La fiche est retirée : un agent du même identifiant, créé plus tard, ne reprend rien d’elle.
pub(super) fn forget(db: &crate::kernel::Base, space: &Space, id: &str) -> AppResult<()> {
    store::forget(db, &space.key(), id)
}
