//! La file des événements entre modules (`module_events.rs`), dans la base de l’espace.

use rusqlite::{params, Connection};
use serde_json::{json, Value};

use crate::kernel::error::AppResult;
use crate::kernel::space::Space;

pub(in crate::functions) fn open(space: &Space) -> AppResult<Connection> {
    let db = space.open_database()?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS _alfred_event_deliveries (
           id INTEGER PRIMARY KEY AUTOINCREMENT, event TEXT NOT NULL, payload TEXT NOT NULL, subscriber TEXT NOT NULL,
           status TEXT NOT NULL, attempts INTEGER NOT NULL DEFAULT 0, error TEXT,
           published_at TEXT NOT NULL, updated_at TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS _alfred_event_deliveries_status ON _alfred_event_deliveries (status, id);",
    )?;
    Ok(db)
}

pub(in crate::functions) fn add_pending(db: &Connection, event: &str, payload: &str, subscriber: &str, now: &str) -> AppResult<()> {
    db.execute(
        "INSERT INTO _alfred_event_deliveries (event, payload, subscriber, status, published_at, updated_at)
         VALUES (?1, ?2, ?3, 'pending', ?4, ?4)",
        params![event, payload, subscriber, now],
    )?;
    Ok(())
}

/// Les livraisons terminées au-delà des dernières gardées s’effacent.
pub(in crate::functions) fn prune_finished(db: &Connection, kept: i64) -> AppResult<()> {
    db.execute(
        "DELETE FROM _alfred_event_deliveries WHERE status != 'pending' AND id <= (SELECT max(id) FROM _alfred_event_deliveries) - ?1",
        [kept],
    )?;
    Ok(())
}

/// Note l’occurrence ; vrai si elle est nouvelle. Les 10 000 dernières sont gardées.
pub(in crate::functions) fn add_occurrence(db: &Connection, event: &str, occurrence: &str) -> AppResult<bool> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS _alfred_event_occurrences (
           id INTEGER PRIMARY KEY AUTOINCREMENT, event TEXT NOT NULL, occurrence TEXT NOT NULL, UNIQUE (event, occurrence));",
    )?;
    let inserted = db.execute(
        "INSERT OR IGNORE INTO _alfred_event_occurrences (event, occurrence) VALUES (?1, ?2)",
        params![event, occurrence],
    )?;
    db.execute(
        "DELETE FROM _alfred_event_occurrences WHERE id <= (SELECT max(id) FROM _alfred_event_occurrences) - 10000",
        [],
    )?;
    Ok(inserted > 0)
}

/// Dernières livraisons, les plus récentes d’abord.
pub(in crate::functions) fn recent(space: &Space, limit: usize) -> AppResult<Vec<Value>> {
    let db = open(space)?;
    let mut statement = db.prepare(
        "SELECT id, event, subscriber, status, attempts, error, published_at, updated_at
         FROM _alfred_event_deliveries ORDER BY id DESC LIMIT ?1",
    )?;
    let rows = statement
        .query_map([limit as i64], |row| {
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "event": row.get::<_, String>(1)?,
                "subscriber": row.get::<_, String>(2)?,
                "status": row.get::<_, String>(3)?,
                "attempts": row.get::<_, i64>(4)?,
                "error": row.get::<_, Option<String>>(5)?,
                "publishedAt": row.get::<_, String>(6)?,
                "updatedAt": row.get::<_, String>(7)?,
            }))
        })?
        .filter_map(Result::ok)
        .collect();
    Ok(rows)
}

/// Les abonnés qui ont une livraison en attente, la plus ancienne d’abord.
pub(in crate::functions) fn waiting_subscribers(db: &Connection) -> AppResult<Vec<String>> {
    let mut statement =
        db.prepare("SELECT DISTINCT subscriber FROM _alfred_event_deliveries WHERE status = 'pending' ORDER BY id")?;
    let found = statement.query_map([], |row| row.get(0))?.filter_map(Result::ok).collect();
    Ok(found)
}

/// Une livraison à faire : `(id, événement, contenu, date de publication, essais)`.
pub(in crate::functions) type Pending = (i64, String, String, String, i64);

pub(in crate::functions) fn next_pending(db: &Connection, subscriber: &str) -> AppResult<Option<Pending>> {
            let mut statement = db.prepare(
                "SELECT id, event, payload, published_at, attempts FROM _alfred_event_deliveries
                 WHERE subscriber = ?1 AND status = 'pending' ORDER BY id LIMIT 1",
            )?;
            let mut rows = statement.query_map([subscriber], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)))?;
            Ok(rows.next().transpose()?)
}

pub(in crate::functions) fn mark(db: &Connection, id: i64, status: &str, attempts: i64, error: Option<&str>) -> AppResult<()> {
    db.execute(
        "UPDATE _alfred_event_deliveries SET status = ?2, attempts = ?3, error = ?4, updated_at = ?5 WHERE id = ?1",
        params![id, status, attempts, error, crate::kernel::app_db::now()],
    )?;
    Ok(())
}
