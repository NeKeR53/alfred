//! Stockage des clients, dans la base d’Alfred : validations de l’utilisateur et résultats du bouton Tester. Les tables
//! sont créées au premier usage, hors de portée d’une écriture dans l’espace.

use rusqlite::{params, Connection, OptionalExtension};

use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

#[track_caller]
pub(in crate::accounts) fn trust_db(state: &AppState) -> AppResult<crate::kernel::held::Guard<'_, Connection>> {
    let db = state.app_db()?;
    db.execute(
        "CREATE TABLE IF NOT EXISTS client_trust (space TEXT NOT NULL, client TEXT NOT NULL, fingerprint TEXT NOT NULL, validated_at TEXT NOT NULL, PRIMARY KEY (space, client))",
        [],
    )?;
    Ok(db)
}

pub(in crate::accounts) fn trusted(db: &Connection, space: &str, client: &str) -> AppResult<Option<String>> {
    Ok(db
        .query_row(
            "SELECT fingerprint FROM client_trust WHERE space = ?1 AND client = ?2",
            params![space, client],
            |row| row.get(0),
        )
        .optional()?)
}

pub(in crate::accounts) fn save_trust(db: &Connection, space: &str, client: &str, fingerprint: &str, at: &str) -> AppResult<()> {
    db.execute(
        "INSERT INTO client_trust (space, client, fingerprint, validated_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (space, client) DO UPDATE SET fingerprint = excluded.fingerprint, validated_at = excluded.validated_at",
        params![space, client, fingerprint, at],
    )?;
    Ok(())
}

pub(in crate::accounts) fn forget_trust(db: &Connection, space: &str, key: &str) -> AppResult<()> {
    db.execute("DELETE FROM client_trust WHERE space = ?1 AND client = ?2", params![space, key])?;
    Ok(())
}

/// La validation du client et de ses instances, puis les accords qui le visent.
pub(in crate::accounts) fn forget_trust_and_grants(db: &Connection, space: &str, id: &str) -> AppResult<()> {
    db.execute(
        "DELETE FROM client_trust WHERE space = ?1 AND (client = ?2 OR client LIKE ?3)",
        params![space, id, format!("{id}#%")],
    )?;
    db.execute(
        "DELETE FROM grants WHERE space = ?1 AND resource = ?2",
        params![space, format!("client:{id}")],
    )?;
    Ok(())
}

#[track_caller]
pub(in crate::accounts) fn tests_db(state: &AppState) -> AppResult<crate::kernel::held::Guard<'_, Connection>> {
    let db = state.app_db()?;
    db.execute(
        "CREATE TABLE IF NOT EXISTS client_tests (space TEXT NOT NULL, client TEXT NOT NULL, fingerprint TEXT NOT NULL, ok INTEGER NOT NULL, message TEXT NOT NULL, tested_at TEXT NOT NULL, reason TEXT, PRIMARY KEY (space, client))",
        [],
    )?;
    // Base d’avant la raison en un mot : la colonne s’ajoute ; déjà là, l’erreur ne compte pas.
    let _ = db.execute("ALTER TABLE client_tests ADD COLUMN reason TEXT", []);
    Ok(db)
}

#[allow(clippy::too_many_arguments)]
pub(in crate::accounts) fn save_test(
    db: &Connection,
    space: &str,
    client: &str,
    fingerprint: &str,
    ok: bool,
    message: &str,
    at: &str,
    reason: Option<&str>,
) -> AppResult<()> {
    db.execute(
        "INSERT INTO client_tests (space, client, fingerprint, ok, message, tested_at, reason) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (space, client) DO UPDATE SET fingerprint = excluded.fingerprint, ok = excluded.ok,
           message = excluded.message, tested_at = excluded.tested_at, reason = excluded.reason",
        params![space, client, fingerprint, ok, message, at, reason],
    )?;
    Ok(())
}

/// Empreinte, réussite, message, date et raison du dernier test.
pub(in crate::accounts) type TestRow = (String, bool, String, String, Option<String>);

pub(in crate::accounts) fn last_test(db: &Connection, space: &str, client: &str) -> AppResult<Option<TestRow>> {
    Ok(db
        .query_row(
            "SELECT fingerprint, ok, message, tested_at, reason FROM client_tests WHERE space = ?1 AND client = ?2",
            params![space, client],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
        )
        .optional()?)
}

pub(in crate::accounts) fn forget_tests(db: &Connection, space: &str, id: &str) -> AppResult<()> {
    db.execute(
        "DELETE FROM client_tests WHERE space = ?1 AND (client = ?2 OR client LIKE ?3)",
        params![space, id, format!("{id}#%")],
    )?;
    Ok(())
}
