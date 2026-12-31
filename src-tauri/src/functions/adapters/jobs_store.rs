//! La base des tâches de fond (`jobs.rs`) : la table `_alfred_jobs` de l’espace.

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use crate::kernel::error::AppResult;
use crate::kernel::space::Space;

pub(in crate::functions) fn open(space: &Space) -> AppResult<Connection> {
    let db = space.open_database()?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS _alfred_jobs (
           id TEXT PRIMARY KEY, module TEXT NOT NULL, function TEXT NOT NULL, title TEXT NOT NULL,
           input TEXT NOT NULL, state TEXT, step INTEGER NOT NULL DEFAULT 0,
           status TEXT NOT NULL, progress REAL, message TEXT, result TEXT, error TEXT,
           attempts INTEGER NOT NULL DEFAULT 0, cancel INTEGER NOT NULL DEFAULT 0,
           started_by TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL, finished_at TEXT);
         CREATE INDEX IF NOT EXISTS _alfred_jobs_status ON _alfred_jobs (status, created_at);",
    )?;
    Ok(db)
}

pub(in crate::functions) fn parse(text: Option<String>) -> Value {
    text.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or(Value::Null)
}

pub(in crate::functions) const COLUMNS: &str =
    "id, module, function, title, input, state, step, status, progress, message, result, error, attempts, cancel, started_by, created_at, updated_at, finished_at";

pub(in crate::functions) fn row_to_json(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    Ok(json!({
        "id": row.get::<_, String>(0)?,
        "module": row.get::<_, String>(1)?,
        "function": row.get::<_, String>(2)?,
        "title": row.get::<_, String>(3)?,
        "input": parse(row.get(4)?),
        "step": row.get::<_, i64>(6)?,
        "status": row.get::<_, String>(7)?,
        "progress": row.get::<_, Option<f64>>(8)?,
        "message": row.get::<_, Option<String>>(9)?.map(|message| crate::kernel::i18n::translate(&message)),
        "result": parse(row.get(10)?),
        // Enregistrée en français ; montrée dans la langue de l’utilisateur.
        "error": row.get::<_, Option<String>>(11)?.map(|error| crate::kernel::i18n::translate(&error)),
        "attempts": row.get::<_, i64>(12)?,
        "cancelRequested": row.get::<_, i64>(13)? != 0,
        "startedBy": row.get::<_, String>(14)?,
        "createdAt": row.get::<_, String>(15)?,
        "updatedAt": row.get::<_, String>(16)?,
        "finishedAt": row.get::<_, Option<String>>(17)?,
    }))
}

pub(in crate::functions) fn find(db: &Connection, id: &str) -> AppResult<Option<Value>> {
    Ok(db.query_row(&format!("SELECT {COLUMNS} FROM _alfred_jobs WHERE id = ?1"), [id], row_to_json).optional()?)
}

/// Tâches de l’espace (ou d’un module), les plus récentes d’abord.
/// Tâches lues sans plafond : celles d’un module, ou seulement celles qui demandent de l’attention (`open` : en
/// attente, en cours ou en échec), pour la page Activité. `limit` absent : toutes.
pub(in crate::functions) fn list(space: &Space, module: Option<&str>, status: Option<&str>, open_only: bool, limit: Option<usize>) -> AppResult<Vec<Value>> {
    let db = open(space)?;
    let mut statement = db.prepare(&format!(
        "SELECT {COLUMNS} FROM _alfred_jobs WHERE (?1 IS NULL OR module = ?1) AND (?2 IS NULL OR status = ?2)
           AND (?3 = 0 OR status IN ('queued', 'running', 'failed'))
         ORDER BY created_at DESC, rowid DESC LIMIT ?4"
    ))?;
    let limit = limit.map_or(-1, |limit| limit as i64);
    let rows = statement
        .query_map(params![module, status, i64::from(open_only), limit], row_to_json)?
        .filter_map(Result::ok)
        .collect();
    Ok(rows)
}

pub(in crate::functions) fn finish(space: &Space, id: &str, status: &str, message: Option<&str>, result: &Value, error: Option<&str>) -> AppResult<()> {
    let now = crate::kernel::app_db::now();
    open(space)?.execute(
        "UPDATE _alfred_jobs SET status = ?2, message = COALESCE(?3, message), result = ?4, error = ?5,
           progress = CASE WHEN ?2 = 'done' THEN 1.0 ELSE progress END, finished_at = ?6, updated_at = ?6, cancel = 0
         WHERE id = ?1",
        params![id, status, message, result.to_string(), error, now],
    )?;
    Ok(())
}

/// Une tâche encore à faire : annulée tout de suite si elle attend.
pub(in crate::functions) fn cancel_queued(db: &Connection, id: &str, now: &str) -> AppResult<()> {
    db.execute(
        "UPDATE _alfred_jobs SET status = 'cancelled', message = 'Annulée', finished_at = ?2, updated_at = ?2
         WHERE id = ?1 AND status = 'queued'",
        params![id, now],
    )?;
    Ok(())
}

pub(in crate::functions) fn request_cancel(db: &Connection, id: &str, now: &str) -> AppResult<()> {
    db.execute("UPDATE _alfred_jobs SET cancel = 1, updated_at = ?2 WHERE id = ?1 AND status = 'running'", params![id, now])?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(in crate::functions) fn insert(db: &Connection, id: &str, module: &str, function: &str, title: &str, input: &Value, started_by: &str, now: &str) -> AppResult<()> {
    db.execute(
        "INSERT INTO _alfred_jobs (id, module, function, title, input, status, started_by, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 'queued', ?6, ?7, ?7)",
        params![id, module, function, title, input.to_string(), started_by, now],
    )?;
    Ok(())
}

pub(in crate::functions) fn prune_finished(db: &Connection, module: &str, kept: i64) -> AppResult<()> {
    db.execute(
        "DELETE FROM _alfred_jobs WHERE module = ?1 AND status IN ('done', 'failed', 'cancelled') AND id NOT IN (
           SELECT id FROM _alfred_jobs WHERE module = ?1 AND status IN ('done', 'failed', 'cancelled')
           ORDER BY created_at DESC LIMIT ?2)",
        params![module, kept],
    )?;
    Ok(())
}

pub(in crate::functions) fn restart(db: &Connection, id: &str) -> AppResult<()> {
    db.execute(
        "UPDATE _alfred_jobs SET status = 'queued', attempts = 0, cancel = 0, error = NULL, finished_at = NULL, updated_at = ?2
         WHERE id = ?1",
        params![id, crate::kernel::app_db::now()],
    )?;
    Ok(())
}

pub(in crate::functions) fn delete(db: &Connection, id: &str) -> AppResult<()> {
    db.execute("DELETE FROM _alfred_jobs WHERE id = ?1", [id])?;
    Ok(())
}

pub(in crate::functions) fn running_ids(db: &Connection) -> AppResult<Vec<String>> {
    let mut statement = db.prepare("SELECT id FROM _alfred_jobs WHERE status = 'running'")?;
    let found = statement.query_map([], |row| row.get(0))?.filter_map(Result::ok).collect();
    Ok(found)
}

/// Les tâches en attente `(identifiant, module)`, les plus anciennes d’abord.
pub(in crate::functions) fn queued(db: &Connection) -> AppResult<Vec<(String, String)>> {
    let mut statement = db.prepare("SELECT id, module FROM _alfred_jobs WHERE status = 'queued' ORDER BY created_at, rowid")?;
    let found = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.filter_map(Result::ok).collect();
    Ok(found)
}

pub(in crate::functions) fn queue(db: &Connection, id: &str) -> AppResult<()> {
    db.execute("UPDATE _alfred_jobs SET status = 'queued' WHERE id = ?1", [id])?;
    Ok(())
}

pub(in crate::functions) fn queue_if_running(db: &Connection, id: &str) -> AppResult<()> {
    db.execute("UPDATE _alfred_jobs SET status = 'queued' WHERE id = ?1 AND status = 'running'", [id])?;
    Ok(())
}

pub(in crate::functions) fn mark_running(db: &Connection, id: &str) -> AppResult<()> {
    db.execute("UPDATE _alfred_jobs SET status = 'running', updated_at = ?2 WHERE id = ?1", params![id, crate::kernel::app_db::now()])?;
    Ok(())
}

/// L’état que la dernière étape a laissé.
pub(in crate::functions) fn saved_state(db: &Connection, id: &str) -> AppResult<Value> {
    Ok(parse(db.query_row("SELECT state FROM _alfred_jobs WHERE id = ?1", [id], |row| row.get(0))?))
}

pub(in crate::functions) fn step_done(db: &Connection, id: &str, state: &Value, progress: Option<f64>, message: Option<&str>) -> AppResult<()> {
    db.execute(
        "UPDATE _alfred_jobs SET state = ?2, step = step + 1, attempts = 0, progress = COALESCE(?3, progress),
           message = COALESCE(?4, message), updated_at = ?5 WHERE id = ?1",
        params![id, state.to_string(), progress, message, crate::kernel::app_db::now()],
    )?;
    Ok(())
}

pub(in crate::functions) fn step_failed(db: &Connection, id: &str, attempts: i64, error: &str) -> AppResult<()> {
    db.execute(
        "UPDATE _alfred_jobs SET attempts = ?2, error = ?3, updated_at = ?4 WHERE id = ?1",
        params![id, attempts, error, crate::kernel::app_db::now()],
    )?;
    Ok(())
}
