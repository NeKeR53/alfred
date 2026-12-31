//! La table `agent_tasks` des travaux de sous-agents (base d’Alfred), sans rien décider.

use rusqlite::{params, Connection, OptionalExtension};

use crate::kernel::error::AppResult;

pub(in crate::agents) fn create_table(db: &Connection) -> AppResult<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS agent_tasks (
           conversation TEXT NOT NULL, task_id TEXT NOT NULL, status TEXT NOT NULL,
           started_at INTEGER NOT NULL, ended_at INTEGER, updated_at INTEGER NOT NULL,
           task TEXT NOT NULL, items TEXT NOT NULL, cut INTEGER NOT NULL,
           PRIMARY KEY (conversation, task_id));",
    )?;
    Ok(())
}

/// Passe tout travail « en cours » à « arrêté ».
pub(in crate::agents) fn stop_running(db: &Connection) -> AppResult<()> {
    db.execute(
        "UPDATE agent_tasks SET status = 'stopped', ended_at = updated_at,
           task = json_set(task, '$.status', 'stopped', '$.endedAt', updated_at, '$.stoppable', json('false'))
         WHERE status = 'running'",
        [],
    )?;
    Ok(())
}

pub(in crate::agents) fn conversation_saved(db: &Connection, conversation: &str) -> AppResult<bool> {
    Ok(db.prepare("SELECT 1 FROM conversations WHERE id = ?1")?.exists(params![conversation])?)
}

/// (tâche, éléments, coupé) du travail gardé.
pub(in crate::agents) fn known(db: &Connection, conversation: &str, task_id: &str) -> AppResult<Option<(String, String, bool)>> {
    Ok(db
        .query_row(
            "SELECT task, items, cut FROM agent_tasks WHERE conversation = ?1 AND task_id = ?2",
            params![conversation, task_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?)
}

/// Un travail à écrire.
pub(in crate::agents) struct Kept<'a> {
    pub conversation: &'a str,
    pub task_id: &'a str,
    pub status: &'a str,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub updated_at: i64,
    pub task: String,
    pub items: String,
    pub cut: bool,
}

pub(in crate::agents) fn save(db: &Connection, kept: &Kept<'_>) -> AppResult<()> {
    db.execute(
        "INSERT INTO agent_tasks (conversation, task_id, status, started_at, ended_at, updated_at, task, items, cut)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT (conversation, task_id) DO UPDATE SET status = excluded.status, started_at = excluded.started_at,
           ended_at = excluded.ended_at, updated_at = excluded.updated_at, task = excluded.task, items = excluded.items, cut = excluded.cut",
        params![
            kept.conversation,
            kept.task_id,
            kept.status,
            kept.started_at,
            kept.ended_at,
            kept.updated_at,
            kept.task,
            kept.items,
            kept.cut,
        ],
    )?;
    Ok(())
}

/// Ne garde de la conversation que les `limit` travaux finis les plus récents.
pub(in crate::agents) fn prune_finished(db: &Connection, conversation: &str, limit: i64) -> AppResult<()> {
    db.execute(
        "DELETE FROM agent_tasks WHERE conversation = ?1 AND status != 'running' AND task_id NOT IN (
           SELECT task_id FROM agent_tasks WHERE conversation = ?1 AND status != 'running' ORDER BY ended_at DESC, rowid DESC LIMIT ?2)",
        params![conversation, limit],
    )?;
    Ok(())
}

pub(in crate::agents) fn forget(db: &Connection, conversation: &str) -> AppResult<()> {
    db.execute("DELETE FROM agent_tasks WHERE conversation = ?1", params![conversation])?;
    Ok(())
}

/// Les tâches de la conversation, sans déroulé, de la plus ancienne à la plus récente.
pub(in crate::agents) fn tasks(db: &Connection, conversation: &str) -> AppResult<Vec<String>> {
    let mut statement = db.prepare("SELECT task FROM agent_tasks WHERE conversation = ?1 ORDER BY started_at, rowid")?;
    let tasks = statement.query_map(params![conversation], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    Ok(tasks)
}

/// (éléments, coupé) d’un travail.
pub(in crate::agents) fn items(db: &Connection, conversation: &str, task_id: &str) -> AppResult<Option<(String, bool)>> {
    Ok(db
        .query_row(
            "SELECT items, cut FROM agent_tasks WHERE conversation = ?1 AND task_id = ?2",
            params![conversation, task_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}
