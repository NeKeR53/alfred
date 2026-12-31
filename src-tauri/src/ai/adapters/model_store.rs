//! La base du modèle des décisions apprises : la panne de son téléchargement, dite une fois.

use rusqlite::Connection;

use crate::kernel::error::AppResult;

pub(in crate::ai) fn forget(db: &Connection, key: &str) -> AppResult<()> {
    db.execute("DELETE FROM settings WHERE key = ?1", [key])?;
    Ok(())
}

/// Note le réglage ; vrai s’il n’y était pas.
pub(in crate::ai) fn note_once(db: &Connection, key: &str) -> AppResult<bool> {
    Ok(db.execute("INSERT OR IGNORE INTO settings (key, value) VALUES (?1, 'true')", [key])? == 1)
}
