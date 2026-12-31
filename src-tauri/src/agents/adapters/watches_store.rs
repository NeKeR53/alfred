//! La base des suivis (`watches`), dans la base de l’espace : lire et écrire, sans rien décider.

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use crate::kernel::clock::now_millis;
use crate::kernel::error::AppResult;
use crate::kernel::space::Space;

pub(in crate::agents) fn open(space: &Space) -> AppResult<Connection> {
    let db = space.open_database()?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS _alfred_agent_watches (
           id TEXT PRIMARY KEY, conversation TEXT NOT NULL, event TEXT NOT NULL, filter TEXT NOT NULL,
           label TEXT NOT NULL, deadline INTEGER NOT NULL, status TEXT NOT NULL, reason TEXT, payload TEXT,
           created_at INTEGER NOT NULL, fired_at INTEGER);
         CREATE INDEX IF NOT EXISTS _alfred_agent_watches_event ON _alfred_agent_watches (status, event);",
    )?;
    Ok(db)
}

fn row(row: &rusqlite::Row) -> rusqlite::Result<Value> {
    let payload: Option<String> = row.get(8)?;
    Ok(json!({
        "id": row.get::<_, String>(0)?,
        "conversation": row.get::<_, String>(1)?,
        "event": row.get::<_, String>(2)?,
        "match": serde_json::from_str::<Value>(&row.get::<_, String>(3)?).unwrap_or(Value::Null),
        "label": row.get::<_, String>(4)?,
        "deadline": row.get::<_, i64>(5)?,
        "status": row.get::<_, String>(6)?,
        "reason": row.get::<_, Option<String>>(7)?,
        "payload": payload.and_then(|text| serde_json::from_str::<Value>(&text).ok()),
        "createdAt": row.get::<_, i64>(9)?,
    }))
}

const COLUMNS: &str = "id, conversation, event, filter, label, deadline, status, reason, payload, created_at";

pub(in crate::agents) fn insert_waiting(
    db: &Connection,
    id: &str,
    conversation: &str,
    event: &str,
    filter: &str,
    label: &str,
    deadline: i64,
    now: i64,
) -> AppResult<()> {
    db.execute(
        "INSERT INTO _alfred_agent_watches (id, conversation, event, filter, label, deadline, status, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'waiting', ?7)",
        params![id, conversation, event, filter, label, deadline, now],
    )?;
    Ok(())
}

/// La trace d’une commande de fond qui vit.
pub(in crate::agents) fn insert_running(db: &Connection, id: &str, conversation: &str, event: &str, label: &str, payload: &str) -> AppResult<()> {
    db.execute(
        "INSERT INTO _alfred_agent_watches (id, conversation, event, filter, label, deadline, status, payload, created_at)
         VALUES (?1, ?2, ?3, 'null', ?4, ?5, 'running', ?6, ?7)",
        params![id, conversation, event, label, i64::MAX, payload, now_millis()],
    )?;
    Ok(())
}

pub(in crate::agents) fn get(db: &Connection, id: &str) -> AppResult<Option<Value>> {
    Ok(db.query_row(&format!("SELECT {COLUMNS} FROM _alfred_agent_watches WHERE id = ?1"), [id], row).optional()?)
}

pub(in crate::agents) fn conversation_of(db: &Connection, id: &str) -> AppResult<Option<String>> {
    Ok(db.query_row("SELECT conversation FROM _alfred_agent_watches WHERE id = ?1", [id], |row| row.get(0)).optional()?)
}

/// En attente, ou déclenchés sans être livrés.
pub(in crate::agents) fn useful(db: &Connection, conversation: Option<&str>) -> AppResult<Vec<Value>> {
    let mut statement = db.prepare(&format!(
        "SELECT {COLUMNS} FROM _alfred_agent_watches WHERE status IN ('waiting', 'fired') AND (?1 IS NULL OR conversation = ?1) ORDER BY created_at"
    ))?;
    let rows = statement.query_map(params![conversation], row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Rend le nombre de suivis annulés.
pub(in crate::agents) fn cancel_waiting(db: &Connection, id: &str, conversation: Option<&str>) -> AppResult<usize> {
    Ok(db.execute(
        "UPDATE _alfred_agent_watches SET status = 'cancelled' WHERE id = ?1 AND status = 'waiting' AND (?2 IS NULL OR conversation = ?2)",
        params![id, conversation],
    )?)
}

pub(in crate::agents) fn cancel_conversation(db: &Connection, conversation: &str) -> AppResult<()> {
    db.execute(
        "UPDATE _alfred_agent_watches SET status = 'cancelled' WHERE conversation = ?1 AND status IN ('running', 'waiting', 'fired')",
        [conversation],
    )?;
    Ok(())
}

pub(in crate::agents) fn forget_running(db: &Connection, id: &str) -> AppResult<()> {
    db.execute("DELETE FROM _alfred_agent_watches WHERE id = ?1 AND status = 'running'", [id])?;
    Ok(())
}

pub(in crate::agents) fn lose_running(db: &Connection, id: &str, cause: &str) -> AppResult<()> {
    db.execute(
        "UPDATE _alfred_agent_watches SET status = 'fired', reason = 'lost', fired_at = ?3,
               payload = json_set(payload, '$.commands[0].cause', ?2)
             WHERE id = ?1 AND status = 'running'",
        params![id, cause, now_millis()],
    )?;
    Ok(())
}

pub(in crate::agents) fn running_ids(db: &Connection) -> AppResult<Vec<String>> {
    let mut statement = db.prepare("SELECT id FROM _alfred_agent_watches WHERE status = 'running'")?;
    let ids = statement.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?;
    Ok(ids)
}

pub(in crate::agents) fn set_payload(db: &Connection, id: Option<&str>, payload: &str) -> AppResult<()> {
    db.execute("UPDATE _alfred_agent_watches SET payload = ?2 WHERE id = ?1", params![id, payload])?;
    Ok(())
}

pub(in crate::agents) fn delete(db: &Connection, id: Option<&str>) -> AppResult<()> {
    db.execute("DELETE FROM _alfred_agent_watches WHERE id = ?1", [id])?;
    Ok(())
}

pub(in crate::agents) fn deliver(db: &Connection, id: &str) -> AppResult<()> {
    db.execute("UPDATE _alfred_agent_watches SET status = 'delivered' WHERE id = ?1 AND status = 'fired'", [id])?;
    Ok(())
}

/// `false` : le suivi n’attendait plus.
pub(in crate::agents) fn fire(db: &Connection, id: &str, reason: &str, payload: Option<&Value>) -> AppResult<bool> {
    Ok(db.execute(
        "UPDATE _alfred_agent_watches SET status = 'fired', reason = ?2, payload = ?3, fired_at = ?4 WHERE id = ?1 AND status = 'waiting'",
        params![id, reason, payload.map(Value::to_string), now_millis()],
    )? > 0)
}

/// (identifiant, filtre) des suivis encore dans leur échéance qui attendent cet événement.
pub(in crate::agents) fn waiting_for(db: &Connection, event: &str) -> AppResult<Vec<(String, String)>> {
    let mut statement =
        db.prepare("SELECT id, filter FROM _alfred_agent_watches WHERE status = 'waiting' AND event = ?1 AND deadline > ?2")?;
    let rows = statement.query_map(params![event, now_millis()], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<Result<_, _>>()?;
    Ok(rows)
}

pub(in crate::agents) fn overdue(db: &Connection) -> AppResult<Vec<String>> {
    let mut statement = db.prepare("SELECT id FROM _alfred_agent_watches WHERE status = 'waiting' AND deadline <= ?1")?;
    let rows = statement.query_map([now_millis()], |row| row.get(0))?.collect::<Result<_, _>>()?;
    Ok(rows)
}
