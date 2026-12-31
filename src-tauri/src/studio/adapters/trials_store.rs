//! Le dernier résultat de chaque test de fonction, dans la base d’Alfred.

use rusqlite::{params, Connection, OptionalExtension};

use crate::kernel::error::AppResult;
use crate::kernel::held::Guard;
use crate::kernel::state::AppState;

pub struct Kept {
    /// Celle de la fonction au moment du test.
    pub fingerprint: String,
    pub status: String,
    pub message: String,
    pub output: String,
    pub tested_at: String,
}

#[track_caller]
pub fn open(state: &AppState) -> AppResult<Guard<'_, Connection>> {
    let db = state.app_db()?;
    db.execute(
        "CREATE TABLE IF NOT EXISTS function_tests (space TEXT NOT NULL, function TEXT NOT NULL, test TEXT NOT NULL, fingerprint TEXT NOT NULL, status TEXT NOT NULL, message TEXT NOT NULL, output TEXT NOT NULL, tested_at TEXT NOT NULL, PRIMARY KEY (space, function, test))",
        [],
    )?;
    Ok(db)
}

pub fn save(db: &Connection, space: &str, function: &str, test: &str, kept: &Kept) -> AppResult<()> {
    db.execute(
        "INSERT INTO function_tests (space, function, test, fingerprint, status, message, output, tested_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT (space, function, test) DO UPDATE SET fingerprint = excluded.fingerprint,
           status = excluded.status, message = excluded.message, output = excluded.output, tested_at = excluded.tested_at",
        params![space, function, test, kept.fingerprint, kept.status, kept.message, kept.output, kept.tested_at],
    )?;
    Ok(())
}

pub fn last(db: &Connection, space: &str, function: &str, test: &str) -> Option<Kept> {
    db.query_row(
        "SELECT fingerprint, status, message, output, tested_at FROM function_tests WHERE space = ?1 AND function = ?2 AND test = ?3",
        params![space, function, test],
        |row| Ok(Kept { fingerprint: row.get(0)?, status: row.get(1)?, message: row.get(2)?, output: row.get(3)?, tested_at: row.get(4)? }),
    )
    .optional()
    .ok()
    .flatten()
}
