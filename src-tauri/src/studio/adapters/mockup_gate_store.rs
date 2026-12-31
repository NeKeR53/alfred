//! Stockage des maquettes montrées : une ligne par conversation.

use rusqlite::{params, Connection, OptionalExtension};

use crate::kernel::error::AppResult;

pub(in crate::studio) fn data(db: &Connection, conversation: &str) -> AppResult<Option<String>> {
    Ok(db
        .query_row("SELECT data FROM mockup_gates WHERE conversation = ?1", params![conversation], |row| row.get(0))
        .optional()?)
}

pub(in crate::studio) fn save(db: &Connection, conversation: &str, data: &str) -> AppResult<()> {
    db.execute(
        "INSERT INTO mockup_gates (conversation, data) VALUES (?1, ?2) ON CONFLICT (conversation) DO UPDATE SET data = excluded.data",
        params![conversation, data],
    )?;
    Ok(())
}

/// La conversation part avec ses maquettes.
pub fn forget(db: &Connection, conversation: &str) -> AppResult<()> {
    db.execute("DELETE FROM mockup_gates WHERE conversation = ?1", params![conversation])?;
    Ok(())
}

/// Les lignes dont le texte contient `name` : conversation et données.
pub(in crate::studio) fn mentioning(db: &Connection, name: &str) -> AppResult<Vec<(String, String)>> {
    let mut statement = db.prepare("SELECT conversation, data FROM mockup_gates WHERE instr(data, ?1) > 0")?;
    let rows = statement
        .query_map(params![name], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}
