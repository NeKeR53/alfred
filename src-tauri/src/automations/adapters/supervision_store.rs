//! Les comptes rendus des passages dans la base d’Alfred.

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use crate::kernel::error::AppResult;

pub(in crate::automations) fn reports_table(db: &Connection) -> AppResult<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS automation_reports (
            id INTEGER PRIMARY KEY AUTOINCREMENT, space TEXT NOT NULL, automation TEXT NOT NULL, owner TEXT NOT NULL,
            at TEXT NOT NULL, status TEXT NOT NULL, report TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS automation_reports_by_owner ON automation_reports (space, owner, id);
         CREATE INDEX IF NOT EXISTS automation_reports_by_automation ON automation_reports (space, automation, id);",
    )?;
    Ok(())
}

/// Range un compte rendu et rend son numéro.
pub(in crate::automations) fn add_report(db: &Connection, space: &str, automation: &str, owner: &str, at: Option<&str>, status: &str, report: &str) -> AppResult<i64> {
    db.execute(
        "INSERT INTO automation_reports (space, automation, owner, at, status, report) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![space, automation, owner, at, status, report],
    )?;
    Ok(db.last_insert_rowid())
}

/// Ne garde que les derniers comptes rendus.
pub(in crate::automations) fn prune_reports(db: &Connection, space: &str, automation: &str, kept: i64) -> AppResult<usize> {
    Ok(db.execute(
        "DELETE FROM automation_reports WHERE space = ?1 AND automation = ?2 AND id NOT IN
           (SELECT id FROM automation_reports WHERE space = ?1 AND automation = ?2 ORDER BY id DESC LIMIT ?3)",
        params![space, automation, kept],
    )?)
}

fn report_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let id: i64 = row.get(0)?;
    let text: String = row.get(1)?;
    let mut value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    value["id"] = json!(id);
    Ok(value)
}

/// Comptes rendus, du plus récent au plus ancien : d’une automatisation, d’un responsable, depuis une date.
pub(in crate::automations) fn read_reports(db: &Connection, space: &str, automation: Option<&str>, owner: Option<&str>, since: Option<&str>, limit: i64) -> AppResult<Vec<Value>> {
    reports_table(db)?;
    let mut statement = db.prepare(
        "SELECT id, report FROM automation_reports WHERE space = ?1 AND (?2 IS NULL OR automation = ?2)
           AND (?3 IS NULL OR owner = ?3) AND (?4 IS NULL OR at >= ?4) ORDER BY id DESC LIMIT ?5",
    )?;
    let rows = statement.query_map(params![space, automation, owner, since, limit], report_row)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Le compte rendu demandé.
pub(in crate::automations) fn one_report(db: &Connection, space: &str, automation: &str, report: i64) -> AppResult<Option<Value>> {
    reports_table(db)?;
    Ok(db
        .query_row(
            "SELECT id, report FROM automation_reports WHERE space = ?1 AND automation = ?2 AND id = ?3",
            params![space, automation, report],
            report_row,
        )
        .optional()?)
}

/// Le passage d’avant celui de ce compte rendu a-t-il échoué ?
pub(in crate::automations) fn failed_before(db: &Connection, space: &str, automation: &str, report: i64) -> bool {
    db.query_row(
        "SELECT status = 'error' FROM automation_reports WHERE space = ?1 AND automation = ?2 AND id < ?3 ORDER BY id DESC LIMIT 1",
        params![space, automation, report],
        |row| row.get(0),
    )
    .unwrap_or(false)
}
