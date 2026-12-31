//! Les tables des scripts gardés dans la base d’Alfred : les exécutions, et les fonctions gardées avec leur accord.

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;

use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;
use crate::skills::kept_scripts::StoredRun;

#[track_caller]
pub(in crate::skills) fn open(state: &AppState) -> AppResult<crate::kernel::held::Guard<'_, Connection>> {
    let db = state.app_db()?;
    // Tables créées au premier usage, dans la base d’Alfred : hors de portée d’une écriture dans l’espace.
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS agent_runs (
            id TEXT PRIMARY KEY, space TEXT NOT NULL, conversation TEXT NOT NULL, at TEXT NOT NULL,
            code TEXT NOT NULL, input TEXT NOT NULL, ok INTEGER NOT NULL, output TEXT NOT NULL, calls TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS kept_functions (
            space TEXT NOT NULL, reference TEXT NOT NULL, conversation TEXT NOT NULL, created_at TEXT NOT NULL,
            accepted TEXT, PRIMARY KEY (space, reference));",
    )?;
    let has_ms: i64 = db.query_row("SELECT COUNT(*) FROM pragma_table_info('agent_runs') WHERE name = 'ms'", [], |row| row.get(0))?;
    if has_ms == 0 {
        db.execute("ALTER TABLE agent_runs ADD COLUMN ms INTEGER", [])?;
    }
    Ok(db)
}

pub(in crate::skills) fn forget_runs_before(db: &Connection, limit: &str) -> AppResult<()> {
    db.execute("DELETE FROM agent_runs WHERE at < ?1", params![limit])?;
    Ok(())
}

pub(in crate::skills) fn insert_run(db: &Connection, space: &str, run: &StoredRun) -> AppResult<()> {
    db.execute(
        "INSERT INTO agent_runs (id, space, conversation, at, code, input, ok, output, calls, ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            run.id,
            space,
            run.conversation,
            run.at,
            run.code,
            run.input.to_string(),
            run.ok,
            run.output.to_string(),
            serde_json::to_string(&run.calls)?,
            run.ms.map(|ms| ms as i64)
        ],
    )?;
    Ok(())
}

fn from_row(row: &rusqlite::Row) -> rusqlite::Result<StoredRun> {
    let text = |index: usize| row.get::<_, String>(index);
    Ok(StoredRun {
        id: text(0)?,
        at: text(1)?,
        conversation: text(2)?,
        code: text(3)?,
        input: serde_json::from_str(&text(4)?).unwrap_or(Value::Null),
        ok: row.get(5)?,
        output: serde_json::from_str(&text(6)?).unwrap_or(Value::Null),
        calls: serde_json::from_str(&text(7)?).unwrap_or_default(),
        ms: row.get::<_, Option<i64>>(8)?.map(|ms| ms.max(0) as u64),
    })
}

const COLUMNS: &str = "id, at, conversation, code, input, ok, output, calls, ms";

pub(in crate::skills) fn run(db: &Connection, space: &str, id: &str) -> AppResult<Option<StoredRun>> {
    Ok(db
        .query_row(&format!("SELECT {COLUMNS} FROM agent_runs WHERE id = ?1 AND space = ?2"), params![id, space], from_row)
        .optional()?)
}

/// La plus récente d’abord.
pub(in crate::skills) fn recent_runs(db: &Connection, space: &str, limit: i64) -> AppResult<Vec<StoredRun>> {
    let mut statement = db.prepare(&format!("SELECT {COLUMNS} FROM agent_runs WHERE space = ?1 ORDER BY at DESC LIMIT ?2"))?;
    let runs = statement.query_map(params![space, limit], from_row)?.collect::<Result<_, _>>()?;
    Ok(runs)
}

pub(in crate::skills) fn kept_references(db: &Connection, space: &str) -> AppResult<Vec<String>> {
    let mut statement = db.prepare("SELECT reference FROM kept_functions WHERE space = ?1")?;
    let rows = statement.query_map(params![space], |row| row.get(0))?;
    Ok(rows.filter_map(Result::ok).collect())
}

/// Référence, conversation et date de chaque fonction gardée, la plus récente d’abord.
pub(in crate::skills) fn kept(db: &Connection, space: &str) -> AppResult<Vec<(String, String, String)>> {
    let mut statement = db.prepare("SELECT reference, conversation, created_at FROM kept_functions WHERE space = ?1 ORDER BY created_at DESC")?;
    let rows = statement.query_map(params![space], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?.collect::<Result<_, _>>()?;
    Ok(rows)
}

/// Garde une fonction sans accord : une ligne déjà là perd le sien.
pub(in crate::skills) fn propose(db: &Connection, space: &str, reference: &str, conversation: &str, at: &str) -> AppResult<()> {
    db.execute(
        "INSERT INTO kept_functions (space, reference, conversation, created_at, accepted) VALUES (?1, ?2, ?3, ?4, NULL)
         ON CONFLICT (space, reference) DO UPDATE SET accepted = NULL, conversation = excluded.conversation",
        params![space, reference, conversation, at],
    )?;
    Ok(())
}

/// `None` : pas de ligne ; `Some(None)` : gardée sans accord ; sinon l’empreinte acceptée.
pub(in crate::skills) fn accepted(db: &Connection, space: &str, reference: &str) -> AppResult<Option<Option<String>>> {
    Ok(db
        .query_row("SELECT accepted FROM kept_functions WHERE space = ?1 AND reference = ?2", params![space, reference], |row| row.get(0))
        .optional()?)
}

pub(in crate::skills) fn accept(db: &Connection, space: &str, reference: &str, print: &str) -> AppResult<()> {
    db.execute("UPDATE kept_functions SET accepted = ?1 WHERE space = ?2 AND reference = ?3", params![print, space, reference])?;
    Ok(())
}

pub(in crate::skills) fn remove_kept(db: &Connection, space: &str, reference: &str) -> AppResult<usize> {
    Ok(db.execute("DELETE FROM kept_functions WHERE space = ?1 AND reference = ?2", params![space, reference])?)
}
