//! La table des départs programmés (`launch.rs`).

use rusqlite::{params, Connection};

use crate::kernel::error::AppResult;

pub fn migrate(db: &Connection) -> AppResult<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS pill_launches (id TEXT PRIMARY KEY, at INTEGER NOT NULL, agent TEXT NOT NULL, data TEXT NOT NULL);")?;
    Ok(())
}

pub(in crate::pill) fn insert(db: &Connection, id: &str, at: i64, agent: &str, data: &str) -> AppResult<()> {
    db.execute("INSERT INTO pill_launches (id, at, agent, data) VALUES (?1, ?2, ?3, ?4)", params![id, at, agent, data])?;
    Ok(())
}

/// Identifiant, heure, agent et question de chaque départ, du plus proche au plus lointain.
pub(in crate::pill) fn all(db: &Connection) -> AppResult<Vec<(String, i64, String, String)>> {
    let mut rows = db.prepare("SELECT id, at, agent, data FROM pill_launches ORDER BY at")?;
    let found = rows.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?.collect::<Result<_, _>>()?;
    Ok(found)
}

/// `true` : il était là, et il est retiré.
pub(in crate::pill) fn delete(db: &Connection, id: &str) -> bool {
    db.execute("DELETE FROM pill_launches WHERE id = ?1", params![id]).is_ok_and(|gone| gone == 1)
}
