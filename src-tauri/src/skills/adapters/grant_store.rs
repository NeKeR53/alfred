//! Les accords « pour cette conversation » donnés aux écritures de Code Mode, dans la base d’Alfred.

use rusqlite::{params, Connection};

use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

#[track_caller]
pub(in crate::skills) fn open(state: &AppState) -> AppResult<crate::kernel::held::Guard<'_, Connection>> {
    let db = state.app_db()?;
    db.execute(
        "CREATE TABLE IF NOT EXISTS code_grants (conversation TEXT NOT NULL, reference TEXT NOT NULL, granted_at TEXT NOT NULL,
         PRIMARY KEY (conversation, reference))",
        [],
    )?;
    Ok(db)
}

pub(in crate::skills) fn granted(db: &Connection, conversation: &str, reference: &str) -> bool {
    db.query_row("SELECT 1 FROM code_grants WHERE conversation = ?1 AND reference = ?2", params![conversation, reference], |_| Ok(())).is_ok()
}

pub(in crate::skills) fn grant(db: &Connection, conversation: &str, reference: &str, at: &str) -> AppResult<()> {
    db.execute("INSERT OR IGNORE INTO code_grants (conversation, reference, granted_at) VALUES (?1, ?2, ?3)", params![conversation, reference, at])?;
    Ok(())
}
