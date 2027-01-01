//! Annuler la dernière modification d’une fiche (AP-165, `docs/agents-et-pastille.md`) : un seul mécanisme, quel que
//! soit le chemin qui l’a écrite (`propose_agent`, `attach_module`, `widen_agent`, `set_agent_icon`, `request_folder`,
//! Réglages › Agents). La fiche d’avant est gardée entière : réglages, consignes, image, dossiers, mémoire.

use base64::Engine;
use super::undo_log::{forget, snapshot, Snapshot};
use serde_json::{json, Value};

use crate::agents::api::scripts::agent_dir;
use super::card::{find, fingerprint, lock_db, write_files};
use super::look;
use crate::agents::adapters::agent_roster_store::set_approval;
use crate::agents::api::{ALFRED, CHANGED};
use crate::agents::adapters::agent_images as images;
use crate::agents::adapters::agent_undo_store as store;
use crate::functions::api::{Functions, Line};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;
use crate::memory::api::Choices;

/// Rend la fiche d’avant la dernière modification, entière.
pub(super) fn undo(state: &AppState, id: &str) -> AppResult<Value> {
    let space = state.space()?;
    let kept = store::kept(&*lock_db(state)?, &space.key(), id)?;
    let Some((before, after)) = kept else {
        return Err(AppError::new("Aucune modification à annuler pour cet agent."));
    };
    let Some(now) = snapshot(state, id)? else {
        return Err(AppError::new(format!("L’agent « {id} » n’existe pas : `alfred agents` les liste.")));
    };
    if serde_json::from_str::<Snapshot>(&after)? != now {
        return Err(AppError::new("La fiche a changé depuis cette modification (fichier retouché à la main) : elle se corrige dans Réglages › Agents."));
    }
    let before: Snapshot = serde_json::from_str(&before)?;
    let created_by = find(state, id)?.map(|agent| agent.created_by).unwrap_or_else(|| "agent".into());
    write_files(&space, &before.definition, &before.instructions)?;
    let dir = agent_dir(&space, id);
    if let Some((name, content)) = &before.image {
        let content = base64::engine::general_purpose::STANDARD.decode(content).map_err(|_| AppError::new("L’image d’avant est illisible."))?;
        images::keep(&dir, name, &content)?;
    }
    look::keep_only_image(&dir, before.definition.icon.as_deref());
    let folders: Vec<(std::path::PathBuf, bool)> = before.folders.iter().map(|(path, writable)| (path.into(), *writable)).collect();
    crate::agents::agent_folders::replace(state, id, &folders)?;
    if before.noted != now.noted {
        state.port::<dyn Choices>().set_noted(state, &super::card::memory_source(id), before.noted)?;
    }
    {
        let db = lock_db(state)?;
        set_approval(&db, &space, id, Some(&fingerprint(&before.definition, &before.instructions)), &created_by)?;
        forget(&db, &space, id)?;
    }
    let definition = &before.definition;
    let title = crate::kernel::i18n::fr(format!("Fiche de « {} » rétablie", definition.name));
    state.port::<dyn Functions>().record(state, Line { kind: "agent", subject: &format!("agent:{id}"), ok: true, duration_ms: None, summary: &title, detail: Some(&json!({ "by": ALFRED })) });
    state.emit(CHANGED, json!({ "agent": id, "harness": true }));
    state.emit("agent:notice", json!({ "title": crate::kernel::i18n::tr(&title), "description": crate::kernel::i18n::tr("Sa fiche se change dans Réglages › Agents.") }));
    Ok(json!({
        "id": id,
        "status": "undone",
        "name": definition.name,
        "mission": definition.mission,
        "next": format!("La fiche de « {} » est revenue telle qu’avant : dis-le en une phrase.", definition.name),
    }))
}
