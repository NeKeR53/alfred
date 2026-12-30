//! Ce que la pastille lit des conversations gardées.

use rusqlite::{params, Connection};

use crate::kernel::error::AppResult;

pub(super) fn data_of(db: &Connection, conversation: &str) -> Option<String> {
    db.query_row("SELECT data FROM conversations WHERE id = ?1", [conversation], |row| row.get(0)).ok()
}

/// Identifiant, en-tête et contenu des conversations de l’espace `space` dont le dernier tour est « en cours ».
pub(super) fn running(db: &Connection, space: &str) -> AppResult<Vec<(String, String, String)>> {
    let mut statement = db.prepare(
        "SELECT id, header, data FROM conversations WHERE space = ?1 AND header IS NOT NULL AND json_extract(header, '$.lastStatus') = 'running' ORDER BY updated_at",
    )?;
    let rows = statement.query_map(params![space], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?.collect::<Result<_, _>>()?;
    Ok(rows)
}
