//! La table `journal` de la base du poste.

use rusqlite::{params, Connection};
use serde_json::Value;

use crate::kernel::app_db::{JournalEntry, JournalFilter};
use crate::kernel::error::AppResult;

pub(in crate::kernel) fn record(db: &Connection, entry: &JournalEntry<'_>, at: &str, kept: u32) -> AppResult<i64> {
    db.execute(
        "INSERT INTO journal (space, at, kind, subject, status, duration_ms, summary, detail)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            entry.space,
            at,
            entry.kind,
            entry.subject,
            entry.status,
            entry.duration_ms.map(|value| value as i64),
            entry.summary,
            entry.detail.map(Value::to_string),
        ],
    )?;
    // Seules les `kept` dernières entrées de l’espace restent.
    db.execute(
        "DELETE FROM journal WHERE space = ?1 AND id <= (SELECT id FROM journal WHERE space = ?1 ORDER BY id DESC LIMIT 1 OFFSET ?2)",
        params![entry.space, kept],
    )?;
    Ok(db.last_insert_rowid())
}

pub(in crate::kernel) fn read(db: &Connection, space: &str, filter: &JournalFilter<'_>, limit: u32) -> AppResult<Vec<Value>> {
    let mut statement = db.prepare(
        "SELECT id, at, kind, subject, status, duration_ms, summary, detail FROM journal
         WHERE space = ?1 AND (?2 IS NULL OR kind = ?2) AND (?3 IS NULL OR subject = ?3)
           AND (?4 IS NULL OR subject = ?4 OR substr(subject, 1, length(?4) + 1) = ?4 || '/')
         ORDER BY id DESC LIMIT ?5",
    )?;
    let rows = statement.query_map(params![space, filter.kind, filter.subject, filter.module, limit], |row| {
        let detail: Option<String> = row.get(7)?;
        Ok(serde_json::json!({
            "id": row.get::<_, i64>(0)?,
            "at": row.get::<_, String>(1)?,
            "kind": row.get::<_, String>(2)?,
            "subject": row.get::<_, String>(3)?,
            "status": row.get::<_, String>(4)?,
            "durationMs": row.get::<_, Option<i64>>(5)?,
            "summary": row.get::<_, String>(6)?,
            "detail": detail.and_then(|text| serde_json::from_str::<Value>(&text).ok()),
        }))
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Par source et sujet, les `per` exécutions les plus récentes, la plus ancienne d’abord.
pub(in crate::kernel) fn recent_runs(db: &Connection, space: &str, kinds: &[&str], per: u32) -> AppResult<Value> {
    let placeholders = kinds.iter().enumerate().map(|(index, _)| format!("?{}", index + 3)).collect::<Vec<_>>().join(", ");
    let mut statement = db.prepare(&format!(
        "SELECT kind, subject, at, status, duration_ms FROM (
           SELECT kind, subject, at, status, duration_ms, id,
                  ROW_NUMBER() OVER (PARTITION BY kind, subject ORDER BY id DESC) AS rank
           FROM journal WHERE space = ?1 AND kind IN ({placeholders})
         ) WHERE rank <= ?2 ORDER BY id ASC"
    ))?;
    let mut values: Vec<&dyn rusqlite::ToSql> = vec![&space, &per];
    for kind in kinds {
        values.push(kind);
    }
    let mut runs = serde_json::Map::new();
    let rows = statement.query_map(values.as_slice(), |row| {
        Ok((
            format!("{}:{}", row.get::<_, String>(0)?, row.get::<_, String>(1)?),
            serde_json::json!({
                "at": row.get::<_, String>(2)?,
                "ok": row.get::<_, String>(3)? == "ok",
                "durationMs": row.get::<_, Option<i64>>(4)?,
            }),
        ))
    })?;
    for row in rows {
        let (key, run) = row?;
        if let Value::Array(list) = runs.entry(key).or_insert_with(|| Value::Array(Vec::new())) {
            list.push(run);
        }
    }
    Ok(Value::Object(runs))
}
