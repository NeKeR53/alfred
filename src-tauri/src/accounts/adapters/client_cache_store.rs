//! La table des réponses gardées, dans la base de l’espace.

use rusqlite::{params, Connection, OptionalExtension};

use crate::kernel::error::AppResult;
use crate::kernel::space::Space;

/// Une réponse à garder.
pub(in crate::accounts) struct Row<'a> {
    pub key: &'a str,
    pub module: &'a str,
    pub client: &'a str,
    pub stored_at: i64,
    pub expires_at: i64,
    pub response: &'a str,
}

fn open(space: &Space) -> AppResult<Connection> {
    let db = space.open_database()?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS _alfred_client_cache (
           key TEXT PRIMARY KEY, module TEXT NOT NULL, client TEXT NOT NULL,
           stored_at INTEGER NOT NULL, expires_at INTEGER NOT NULL, response TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS _alfred_client_cache_owner ON _alfred_client_cache (module, client);",
    )?;
    Ok(db)
}

/// La réponse de cette clé encore valable à `now`, avec l’heure de sa mise de côté.
pub(in crate::accounts) fn read(space: &Space, key: &str, now: i64) -> AppResult<Option<(String, i64)>> {
    let db = open(space)?;
    let row = db
        .query_row(
            "SELECT response, stored_at FROM _alfred_client_cache WHERE key = ?1 AND expires_at > ?2",
            params![key, now],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(row)
}

/// Garde la réponse et retire celles qui sont périmées à son heure.
pub(in crate::accounts) fn save(space: &Space, row: &Row) -> AppResult<()> {
    let db = open(space)?;
    db.execute(
        "INSERT OR REPLACE INTO _alfred_client_cache (key, module, client, stored_at, expires_at, response)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![row.key, row.module, row.client, row.stored_at, row.expires_at, row.response],
    )?;
    db.execute("DELETE FROM _alfred_client_cache WHERE expires_at <= ?1", [row.stored_at])?;
    Ok(())
}

pub(in crate::accounts) fn delete(space: &Space, module: &str, client: &str) -> AppResult<usize> {
    Ok(open(space)?.execute("DELETE FROM _alfred_client_cache WHERE module = ?1 AND client = ?2", params![module, client])?)
}
