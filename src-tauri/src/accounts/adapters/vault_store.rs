//! Stockage du coffre : ce que la base retient de chaque entrée, jamais un secret.

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::json;

use crate::accounts::vault::Entry;
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

/// Écrit d’un bloc un fichier que l’utilisateur seul peut lire.
pub(in crate::accounts) fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    crate::kernel::adapters::atomic::write(path, bytes, true)
}

/// Le fichier du coffre de développement.
pub(in crate::accounts) fn dev_file_text(path: &std::path::Path) -> std::io::Result<String> {
    std::fs::read_to_string(path)
}

/// `ALFRED_DEV_KEYCHAIN`, si l’environnement la donne.
pub(in crate::accounts) fn keychain_variable() -> Option<String> {
    std::env::var("ALFRED_DEV_KEYCHAIN").ok()
}

/// La base, avec la table du coffre.
pub(in crate::accounts) fn lock_db(state: &AppState) -> AppResult<crate::kernel::held::Guard<'_, Connection>> {
    let db = state.app_db()?;
    // La table est créée au premier usage : le coffre n’impose aucune migration au reste de la base.
    db.execute(
        "CREATE TABLE IF NOT EXISTS vault_entries (id TEXT PRIMARY KEY, label TEXT NOT NULL, kind TEXT NOT NULL, meta TEXT NOT NULL, updated_at TEXT NOT NULL)",
        [],
    )?;
    Ok(db)
}

fn entry_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Entry> {
    let meta: String = row.get(3)?;
    Ok(Entry {
        id: row.get(0)?,
        label: row.get(1)?,
        kind: row.get(2)?,
        meta: serde_json::from_str(&meta).unwrap_or_else(|_| json!({})),
        updated_at: row.get(4)?,
    })
}

pub(in crate::accounts) fn all(db: &Connection) -> AppResult<Vec<Entry>> {
    let mut statement =
        db.prepare("SELECT id, label, kind, meta, updated_at FROM vault_entries ORDER BY label COLLATE NOCASE, id")?;
    let rows = statement.query_map([], entry_from_row)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub(in crate::accounts) fn find(db: &Connection, id: &str) -> AppResult<Option<Entry>> {
    Ok(db
        .query_row(
            "SELECT id, label, kind, meta, updated_at FROM vault_entries WHERE id = ?1",
            params![id],
            entry_from_row,
        )
        .optional()?)
}

pub(in crate::accounts) fn save(db: &Connection, saved: &Entry) -> AppResult<()> {
    db.execute(
        "INSERT INTO vault_entries (id, label, kind, meta, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (id) DO UPDATE SET label = excluded.label, meta = excluded.meta, updated_at = excluded.updated_at",
        params![saved.id, saved.label, saved.kind, saved.meta.to_string(), saved.updated_at],
    )?;
    Ok(())
}

pub(in crate::accounts) fn delete(db: &Connection, id: &str) -> AppResult<()> {
    db.execute("DELETE FROM vault_entries WHERE id = ?1", params![id])?;
    Ok(())
}
