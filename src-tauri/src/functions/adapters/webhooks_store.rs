//! Les secrets des webhooks (`webhooks.rs`), dans la base d’Alfred.

use rusqlite::{params, Connection, OptionalExtension};

use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

#[track_caller]

pub(in crate::functions) fn lock_db(state: &AppState) -> AppResult<crate::kernel::held::Guard<'_, Connection>> {
    let db = state.app_db()?;
    // Table créée au premier usage : les webhooks n’imposent aucune migration au reste de la base.
    db.execute(
        "CREATE TABLE IF NOT EXISTS webhook_secrets (space TEXT, hook TEXT, secret TEXT, created_at TEXT, last_received_at TEXT, PRIMARY KEY (space, hook))",
        [],
    )?;
    Ok(db)
}

pub(in crate::functions) fn secret(db: &Connection, space: &str, hook: &str) -> AppResult<Option<String>> {
    Ok(db
        .query_row("SELECT secret FROM webhook_secrets WHERE space = ?1 AND hook = ?2", params![space, hook], |row| {
            row.get::<_, Option<String>>(0)
        })
        .optional()?
        .flatten())
}

/// Garde le secret déjà là, s’il y en a un.
pub(in crate::functions) fn keep_or_set(db: &Connection, space: &str, hook: &str, secret: &str) -> AppResult<()> {
    db.execute(
        "INSERT INTO webhook_secrets (space, hook, secret, created_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (space, hook) DO UPDATE SET secret = COALESCE(webhook_secrets.secret, excluded.secret)",
        params![space, hook, secret, crate::kernel::app_db::now()],
    )?;
    Ok(())
}

pub(in crate::functions) fn recorded(db: &Connection, space: &str, hook: &str) -> AppResult<String> {
    Ok(db.query_row(
        "SELECT secret FROM webhook_secrets WHERE space = ?1 AND hook = ?2",
        params![space, hook],
        |row| row.get(0),
    )?)
}

pub(in crate::functions) fn replace(db: &Connection, space: &str, hook: &str, secret: &str) -> AppResult<()> {
    db.execute(
        "INSERT INTO webhook_secrets (space, hook, secret, created_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (space, hook) DO UPDATE SET secret = excluded.secret, created_at = excluded.created_at",
        params![space, hook, secret, crate::kernel::app_db::now()],
    )?;
    Ok(())
}

pub(in crate::functions) fn received(db: &Connection, space: &str, hook: &str) {
    let _ = db.execute(
        "UPDATE webhook_secrets SET last_received_at = ?3 WHERE space = ?1 AND hook = ?2",
        params![space, hook, crate::kernel::app_db::now()],
    );
}

pub(in crate::functions) fn last_received(db: &Connection, space: &str, hook: &str) -> Option<String> {
    db.query_row(
        "SELECT last_received_at FROM webhook_secrets WHERE space = ?1 AND hook = ?2",
        params![space, hook],
        |row| row.get::<_, Option<String>>(0),
    )
    .optional()
    .ok()
    .flatten()
    .flatten()
}

pub(in crate::functions) fn delete(db: &Connection, space: &str, hook: &str) -> AppResult<()> {
    db.execute("DELETE FROM webhook_secrets WHERE space = ?1 AND hook = ?2", params![space, hook])?;
    Ok(())
}
