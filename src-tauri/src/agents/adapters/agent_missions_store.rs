//! La base des demandes de mission (`agent_missions.rs`), dans la base de l’espace.

use rusqlite::{params, Connection, OptionalExtension};

use crate::agents::mission_request::Request;
use crate::kernel::error::AppResult;
use crate::kernel::space::Space;

pub(in crate::agents) fn open(space: &Space) -> AppResult<Connection> {
    let db = space.open_database()?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS _alfred_agent_missions (
           id TEXT PRIMARY KEY, from_agent TEXT NOT NULL, from_conversation TEXT NOT NULL, to_agent TEXT NOT NULL,
           mission TEXT NOT NULL, reason TEXT NOT NULL, status TEXT NOT NULL, created_at INTEGER NOT NULL,
           decided_at INTEGER, decision TEXT);",
    )?;
    Ok(db)
}

pub(in crate::agents) fn read(db: &Connection, id: &str) -> AppResult<Option<Request>> {
    Ok(db
        .query_row(
            "SELECT id, from_agent, from_conversation, to_agent, mission, reason, status FROM _alfred_agent_missions WHERE id = ?1",
            [id],
            |row| {
                Ok(Request {
                    id: row.get(0)?,
                    from: row.get(1)?,
                    from_conversation: row.get(2)?,
                    to: row.get(3)?,
                    mission: row.get(4)?,
                    reason: row.get(5)?,
                    status: row.get(6)?,
                })
            },
        )
        .optional()?)
}

pub(in crate::agents) fn set_status(db: &Connection, id: &str, status: &str, decision: Option<&str>) -> AppResult<()> {
    db.execute(
        "UPDATE _alfred_agent_missions SET status = ?2, decision = ?3, decided_at = ?4 WHERE id = ?1",
        params![id, status, decision, chrono::Utc::now().timestamp_millis()],
    )?;
    Ok(())
}

pub(in crate::agents) fn insert_pending(db: &Connection, id: &str, from: &str, from_conversation: &str, to: &str, mission: &str, reason: &str) -> AppResult<()> {
    db.execute(
        "INSERT INTO _alfred_agent_missions (id, from_agent, from_conversation, to_agent, mission, reason, status, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'pending', ?7)",
        params![id, from, from_conversation, to, mission, reason, chrono::Utc::now().timestamp_millis()],
    )?;
    Ok(())
}

pub(in crate::agents) fn set_target(db: &Connection, id: &str, to: &str) -> AppResult<()> {
    db.execute("UPDATE _alfred_agent_missions SET to_agent = ?2 WHERE id = ?1", params![id, to])?;
    Ok(())
}
