//! La table `agent_scopes` de la base du poste.

use rusqlite::{params, Connection, OptionalExtension};

use crate::kernel::error::AppResult;

pub(in crate::kernel) fn put(db: &Connection, conversation: &str, module: &str, functions: &str) -> AppResult<()> {
    db.execute(
        "INSERT INTO agent_scopes (conversation, module, functions) VALUES (?1, ?2, ?3)
         ON CONFLICT (conversation) DO UPDATE SET module = excluded.module, functions = excluded.functions",
        params![conversation, module, functions],
    )?;
    Ok(())
}

pub(in crate::kernel) fn delete(db: &Connection, conversation: &str) -> AppResult<()> {
    db.execute("DELETE FROM agent_scopes WHERE conversation = ?1", params![conversation])?;
    Ok(())
}

/// Les périmètres des modules `modules` posés sur des conversations qui ne sont pas `kept` (motifs `LIKE`).
pub(in crate::kernel) fn delete_of_modules_outside(db: &Connection, modules: &str, kept: &str) -> AppResult<()> {
    db.execute("DELETE FROM agent_scopes WHERE module LIKE ?1 AND conversation NOT LIKE ?2", params![modules, kept])?;
    Ok(())
}

pub(in crate::kernel) fn rename_module(db: &Connection, source: &str, target: &str) -> AppResult<()> {
    db.execute("UPDATE agent_scopes SET module = ?2 WHERE module = ?1", params![source, target])?;
    Ok(())
}

/// (module, fonctions en JSON) du périmètre de la conversation.
pub(in crate::kernel) fn of(db: &Connection, conversation: &str) -> AppResult<Option<(String, String)>> {
    let row = db
        .query_row("SELECT module, functions FROM agent_scopes WHERE conversation = ?1", params![conversation], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()?;
    Ok(row)
}
