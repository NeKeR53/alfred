//! La base des repreneurs d’un agent retiré (base d’Alfred), sans rien décider.

use rusqlite::{params, Connection, OptionalExtension};

use crate::kernel::error::AppResult;

const HEIRS: &str = "CREATE TABLE IF NOT EXISTS agent_heirs (space TEXT NOT NULL, id TEXT NOT NULL, heir TEXT NOT NULL, PRIMARY KEY (space, id));";

pub(in crate::agents) fn create_table(db: &Connection) -> AppResult<()> {
    db.execute_batch(HEIRS)?;
    Ok(())
}

pub(in crate::agents) fn heir_of(db: &Connection, space: &str, id: &str) -> AppResult<Option<String>> {
    Ok(db.query_row("SELECT heir FROM agent_heirs WHERE space = ?1 AND id = ?2", params![space, id], |row| row.get(0)).optional()?)
}

pub(in crate::agents) fn set_heir(db: &Connection, space: &str, id: &str, heir: &str) -> AppResult<()> {
    db.execute("INSERT OR REPLACE INTO agent_heirs (space, id, heir) VALUES (?1, ?2, ?3)", params![space, id, heir])?;
    Ok(())
}

pub(in crate::agents) fn forget_heir(db: &Connection, space: &str, id: &str) -> AppResult<()> {
    db.execute("DELETE FROM agent_heirs WHERE space = ?1 AND id = ?2", params![space, id])?;
    Ok(())
}
