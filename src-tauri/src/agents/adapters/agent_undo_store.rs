//! La base du « Annuler » d’une fiche (base d’Alfred), sans rien décider.

use rusqlite::{params, Connection, OptionalExtension};

use crate::kernel::error::AppResult;

const TABLE: &str = "CREATE TABLE IF NOT EXISTS agent_undo (
    space TEXT NOT NULL, id TEXT NOT NULL, before TEXT NOT NULL, after TEXT NOT NULL, PRIMARY KEY (space, id));";

pub(in crate::agents) fn keep(db: &Connection, space: &str, id: &str, before: &str, after: &str) -> AppResult<()> {
    db.execute_batch(TABLE)?;
    db.execute("INSERT OR REPLACE INTO agent_undo (space, id, before, after) VALUES (?1, ?2, ?3, ?4)", params![space, id, before, after])?;
    Ok(())
}

/// (avant, après) de la dernière modification.
pub(in crate::agents) fn kept(db: &Connection, space: &str, id: &str) -> AppResult<Option<(String, String)>> {
    db.execute_batch(TABLE)?;
    Ok(db
        .query_row("SELECT before, after FROM agent_undo WHERE space = ?1 AND id = ?2", params![space, id], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?)
}

pub(in crate::agents) fn forget(db: &Connection, space: &str, id: &str) -> AppResult<()> {
    db.execute_batch(TABLE)?;
    db.execute("DELETE FROM agent_undo WHERE space = ?1 AND id = ?2", params![space, id])?;
    Ok(())
}
