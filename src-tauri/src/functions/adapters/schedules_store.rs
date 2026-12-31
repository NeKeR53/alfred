//! L’état des tâches planifiées (`schedules.rs`), dans la base d’Alfred : pause et dernière exécution sont propres au
//! poste.

use rusqlite::{params, Connection, OptionalExtension};

use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

#[track_caller]

pub(in crate::functions) fn lock_db(state: &AppState) -> AppResult<crate::kernel::held::Guard<'_, Connection>> {
    let db = state.app_db()?;
    db.execute(
        "CREATE TABLE IF NOT EXISTS schedule_state (space TEXT, schedule TEXT, enabled INTEGER NOT NULL DEFAULT 1, last_run_at TEXT, last_status TEXT, last_error TEXT, PRIMARY KEY (space, schedule))",
        [],
    )?;
    // Ancien rythme choisi par l’utilisateur : retiré, une tâche suit toujours le rythme de son module.
    db.execute("DROP TABLE IF EXISTS schedule_cadence", [])?;
    Ok(db)
}

#[derive(Debug, Clone)]
pub(in crate::functions) struct RunState {
    pub(in crate::functions) enabled: bool,
    pub(in crate::functions) last_run_at: Option<String>,
    pub(in crate::functions) last_status: Option<String>,
    pub(in crate::functions) last_error: Option<String>,
}

pub(in crate::functions) fn find(db: &Connection, space: &str, schedule: &str) -> AppResult<Option<RunState>> {
    Ok(db
        .query_row(
            "SELECT enabled, last_run_at, last_status, last_error FROM schedule_state WHERE space = ?1 AND schedule = ?2",
            params![space, schedule],
            |row| {
                Ok(RunState {
                    enabled: row.get::<_, i64>(0)? != 0,
                    last_run_at: row.get(1)?,
                    last_status: row.get(2)?,
                    last_error: row.get(3)?,
                })
            },
        )
        .optional()?)
}

pub(in crate::functions) fn started(db: &Connection, space: &str, schedule: &str, at: &str, status: &str) -> rusqlite::Result<usize> {
    db.execute(
        "INSERT INTO schedule_state (space, schedule, last_run_at, last_status, last_error) VALUES (?1, ?2, ?3, ?4, NULL)
         ON CONFLICT (space, schedule) DO UPDATE SET last_run_at = excluded.last_run_at, last_status = excluded.last_status, last_error = NULL",
        params![space, schedule, at, status],
    )
}

pub(in crate::functions) fn ended(db: &Connection, space: &str, schedule: &str, status: &str, error: Option<&str>) -> rusqlite::Result<usize> {
    db.execute(
        "UPDATE schedule_state SET last_status = ?3, last_error = ?4 WHERE space = ?1 AND schedule = ?2",
        params![space, schedule, status, error],
    )
}

pub(in crate::functions) fn delete(db: &Connection, space: &str, schedule: &str) -> AppResult<()> {
    db.execute(
        "DELETE FROM schedule_state WHERE space = ?1 AND schedule = ?2",
        params![space, schedule],
    )?;
    Ok(())
}

pub(in crate::functions) fn set_enabled(db: &Connection, space: &str, schedule: &str, enabled: bool) -> AppResult<()> {
    db.execute(
        "INSERT INTO schedule_state (space, schedule, enabled) VALUES (?1, ?2, ?3)
         ON CONFLICT (space, schedule) DO UPDATE SET enabled = excluded.enabled",
        params![space, schedule, i64::from(enabled)],
    )?;
    Ok(())
}

/// L’état de chaque tâche renommée (ancien nom, nouveau) la suit, sauf si le nouveau nom a déjà le sien.
pub(in crate::functions) fn rename(state: &AppState, space: &str, renames: &[(String, String)]) -> AppResult<()> {
    let db = lock_db(state)?;
    for (old, new) in renames {
        db.execute("UPDATE OR IGNORE schedule_state SET schedule = ?3 WHERE space = ?1 AND schedule = ?2", params![space, old, new])?;
    }
    Ok(())
}
