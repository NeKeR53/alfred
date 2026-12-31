//! Qui possède chaque clé du coffre reliée à un skill : la table `vault_owners` de la base d’Alfred.

use rusqlite::{params, Connection, OptionalExtension};

use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

#[track_caller]
pub(in crate::skills) fn open(state: &AppState) -> AppResult<crate::kernel::held::Guard<'_, Connection>> {
    let db = state.app_db()?;
    db.execute("CREATE TABLE IF NOT EXISTS vault_owners (secret TEXT PRIMARY KEY, kind TEXT NOT NULL, owner TEXT NOT NULL)", [])?;
    Ok(db)
}

/// Le propriétaire écrit, tel qu’il est rangé.
pub(in crate::skills) fn owner(db: &Connection, secret: &str) -> AppResult<Option<String>> {
    Ok(db.query_row("SELECT owner FROM vault_owners WHERE secret = ?1", [secret], |row| row.get(0)).optional()?)
}

/// Chaque clé et son propriétaire, par nom de clé.
pub(in crate::skills) fn owners(db: &Connection) -> AppResult<Vec<(String, String)>> {
    let mut statement = db.prepare("SELECT secret, owner FROM vault_owners ORDER BY secret")?;
    let rows = statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?.collect::<Result<_, _>>()?;
    Ok(rows)
}

pub(in crate::skills) fn set_owner(db: &Connection, secret: &str, kind: &str, owner: &str) -> AppResult<()> {
    db.execute(
        "INSERT INTO vault_owners (secret, kind, owner) VALUES (?1, ?2, ?3)
         ON CONFLICT (secret) DO UPDATE SET kind = excluded.kind, owner = excluded.owner",
        params![secret, kind, owner],
    )?;
    Ok(())
}

pub(in crate::skills) fn forget(db: &Connection, secret: &str) -> AppResult<()> {
    db.execute("DELETE FROM vault_owners WHERE secret = ?1", [secret])?;
    Ok(())
}
