//! La base du « Annuler » des règles d’un agent (base d’Alfred), sans rien décider.

use rusqlite::{params, Connection, OptionalExtension};

use crate::kernel::error::AppResult;

const TABLE: &str = "CREATE TABLE IF NOT EXISTS agent_rules_undo (
    space TEXT NOT NULL, agent TEXT NOT NULL, before TEXT NOT NULL, after TEXT NOT NULL, PRIMARY KEY (space, agent));";

pub(in crate::agents) fn create_table(db: &Connection) -> AppResult<()> {
    db.execute_batch(TABLE)?;
    Ok(())
}

pub(in crate::agents) fn keep(db: &Connection, space: &str, agent: &str, before: &str, after: &str) -> AppResult<()> {
    db.execute("INSERT OR REPLACE INTO agent_rules_undo (space, agent, before, after) VALUES (?1, ?2, ?3, ?4)", params![space, agent, before, after])?;
    Ok(())
}

pub(in crate::agents) fn forget(db: &Connection, space: &str, agent: &str) -> AppResult<()> {
    db.execute("DELETE FROM agent_rules_undo WHERE space = ?1 AND agent = ?2", params![space, agent])?;
    Ok(())
}

/// (avant, après) du dernier changement.
pub(in crate::agents) fn kept(db: &Connection, space: &str, agent: &str) -> AppResult<Option<(String, String)>> {
    Ok(db
        .query_row(
            "SELECT before, after FROM agent_rules_undo WHERE space = ?1 AND agent = ?2",
            params![space, agent],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}
