//! Annuler la dernière modification d’une fiche (AP-165, `docs/agents-et-pastille.md`) : un seul mécanisme, quel que
//! soit le chemin qui l’a écrite (`propose_agent`, `attach_module`, `widen_agent`, `set_agent_icon`, `request_folder`,
//! Réglages › Agents). La fiche d’avant est gardée entière : réglages, consignes, image, dossiers, mémoire.

use base64::Engine;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{agent_dir, find, fingerprint, lock_db, look, set_approval, write_files, Definition, ALFRED, CHANGED};
use crate::functions::api::{Functions, Line};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use crate::memory::api::Choices;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Snapshot {
    definition: Definition,
    instructions: String,
    /// Image de la fiche (`icon.<ext>`) : son nom et son contenu en base64.
    image: Option<(String, String)>,
    folders: Vec<(String, bool)>,
    /// Les notes de l’agent entrent-elles dans la mémoire ?
    noted: bool,
}

const TABLE: &str = "CREATE TABLE IF NOT EXISTS agent_undo (
    space TEXT NOT NULL, id TEXT NOT NULL, before TEXT NOT NULL, after TEXT NOT NULL, PRIMARY KEY (space, id));";

/// La fiche telle qu’elle est ; `None` : pas de fiche lisible.
pub(crate) fn snapshot(state: &AppState, id: &str) -> AppResult<Option<Snapshot>> {
    let Some(agent) = find(state, id)?.filter(|agent| !agent.built_in && agent.error.is_none()) else { return Ok(None) };
    let space = state.space()?;
    let image = agent.definition.icon.as_deref().filter(|icon| look::is_image(icon)).and_then(|name| {
        let content = std::fs::read(agent_dir(&space, id).join(name)).ok()?;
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
    db.execute_batch(TABLE)?;
    db.execute(
        "INSERT OR REPLACE INTO agent_undo (space, id, before, after) VALUES (?1, ?2, ?3, ?4)",
        params![space.key(), id, serde_json::to_string(&before)?, serde_json::to_string(&after)?],
    )?;
    Ok(())
}

/// La fiche est retirée : un agent du même identifiant, créé plus tard, ne reprend rien d’elle.
pub(super) fn forget(db: &rusqlite::Connection, space: &Space, id: &str) -> AppResult<()> {
    db.execute_batch(TABLE)?;
    db.execute("DELETE FROM agent_undo WHERE space = ?1 AND id = ?2", params![space.key(), id])?;
    Ok(())
}

/// Rend la fiche d’avant la dernière modification, entière.
pub(super) fn undo(state: &AppState, id: &str) -> AppResult<Value> {
    let space = state.space()?;
    let kept: Option<(String, String)> = {
        let db = lock_db(state)?;
        db.execute_batch(TABLE)?;
        db.query_row("SELECT before, after FROM agent_undo WHERE space = ?1 AND id = ?2", params![space.key(), id], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?
    };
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
        std::fs::write(dir.join(name), content)?;
    }
    look::keep_only_image(&dir, before.definition.icon.as_deref());
    let folders: Vec<(std::path::PathBuf, bool)> = before.folders.iter().map(|(path, writable)| (path.into(), *writable)).collect();
    crate::agents::agent_folders::replace(state, id, &folders)?;
    if before.noted != now.noted {
        state.port::<dyn Choices>().set_noted(state, &super::memory_source(id), before.noted)?;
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
