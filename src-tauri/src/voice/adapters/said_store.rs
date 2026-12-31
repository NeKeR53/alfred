//! La table des phrases dites (`voice_said`), dans la base du poste.

use rusqlite::{params, Connection};
use serde_json::{json, Value};

use crate::kernel::error::AppResult;

pub fn migrate(db: &Connection) -> AppResult<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS voice_said (
           id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, conversation TEXT NOT NULL, agent TEXT NOT NULL,
           phrase TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS voice_said_conversation ON voice_said (conversation, id DESC);",
    )?;
    Ok(())
}

/// Rend l’identifiant de la phrase écrite.
pub fn insert(db: &Connection, at: i64, conversation: &str, agent: &str, phrase: &str) -> AppResult<i64> {
    db.execute(
        "INSERT INTO voice_said (at, conversation, agent, phrase) VALUES (?1, ?2, ?3, ?4)",
        params![at, conversation, agent, phrase],
    )?;
    Ok(db.last_insert_rowid())
}

pub fn delete_up_to(db: &Connection, id: i64) -> AppResult<()> {
    db.execute("DELETE FROM voice_said WHERE id <= ?1", [id])?;
    Ok(())
}

/// Les `limit` dernières phrases d’une conversation, de la plus ancienne à la plus récente.
pub fn last_of(db: &Connection, conversation: &str, limit: i64) -> AppResult<Vec<Value>> {
    let mut statement = db.prepare(
        "SELECT at, agent, phrase FROM (
           SELECT id, at, agent, phrase FROM voice_said WHERE conversation = ?1 ORDER BY id DESC LIMIT ?2) ORDER BY id",
    )?;
    let rows = statement.query_map(params![conversation, limit], |row| {
        Ok(json!({
            "at": row.get::<_, i64>(0)?, "conversation": conversation,
            "agent": row.get::<_, String>(1)?, "phrase": row.get::<_, String>(2)?,
        }))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}
