//! Stockage des minuteurs et rappels.

use rusqlite::{params, Connection};

use crate::desk::alarms::Alarm;
use crate::desk::api::Kind;
use crate::kernel::error::AppResult;

pub fn migrate(db: &Connection) -> AppResult<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS desk_alarms (id TEXT PRIMARY KEY, at INTEGER NOT NULL, kind TEXT NOT NULL, subject TEXT);")?;
    Ok(())
}

/// Dans l’ordre où ils sonneront.
pub(in crate::desk) fn all(db: &Connection) -> AppResult<Vec<Alarm>> {
    let mut rows = db.prepare("SELECT id, at, kind, subject FROM desk_alarms ORDER BY at, rowid")?;
    let found = rows
        .query_map([], |row| {
            let kind: String = row.get(2)?;
            Ok(Alarm { id: row.get(0)?, at: row.get(1)?, kind: if kind == "timer" { Kind::Timer } else { Kind::Reminder }, subject: row.get(3)? })
        })?
        .collect::<Result<_, _>>()?;
    Ok(found)
}

pub(in crate::desk) fn earliest(db: &Connection) -> Option<i64> {
    db.query_row("SELECT MIN(at) FROM desk_alarms", [], |row| row.get::<_, Option<i64>>(0)).ok().flatten()
}

pub(in crate::desk) fn insert(db: &Connection, id: &str, at: i64, kind: &str, subject: Option<&str>) -> AppResult<()> {
    db.execute("INSERT INTO desk_alarms (id, at, kind, subject) VALUES (?1, ?2, ?3, ?4)", params![id, at, kind, subject])?;
    Ok(())
}

/// Rend le nombre de lignes retirées.
pub(in crate::desk) fn delete(db: &Connection, id: &str) -> AppResult<usize> {
    Ok(db.execute("DELETE FROM desk_alarms WHERE id = ?1", params![id])?)
}
