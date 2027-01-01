//! Les départs datés, les lectures d’agenda et leurs repères dans la base d’Alfred.

use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;

use crate::automations::agenda_event::{raw_events, stored_events, Departed, Event, Seen, SourceRow};
use crate::automations::instant::{iso, parsed};
use crate::kernel::error::AppResult;

pub(in crate::automations) fn source_row(db: &Connection, space: &str, source: &str) -> AppResult<SourceRow> {
    Ok(db
        .query_row(
            "SELECT events, from_at, to_at, read_at, tried_at, failing_since, error, told, secret FROM calendar_reads WHERE space = ?1 AND source = ?2",
            params![space, source],
            |row| {
                let events: Option<String> = row.get(0)?;
                let seen = match (events, parsed(row.get(1)?), parsed(row.get(2)?), parsed(row.get(3)?)) {
                    (Some(events), Some(from), Some(to), Some(at)) => Some(Seen { events: stored_events(&events), from, to, at }),
                    _ => None,
                };
                Ok(SourceRow {
                    seen,
                    tried: parsed(row.get(4)?),
                    failing_since: parsed(row.get(5)?),
                    error: row.get(6)?,
                    told: row.get::<_, Option<i64>>(7)?.unwrap_or(0) != 0,
                    secret: row.get(8)?,
                })
            },
        )
        .optional()?
        .unwrap_or_default())
}

/// Tables et colonnes des déclencheurs datés, dans la base d’Alfred.
pub(in crate::automations) fn tables(db: &Connection) -> AppResult<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS automation_departures (
            space TEXT NOT NULL, automation TEXT NOT NULL, event TEXT NOT NULL, planned TEXT NOT NULL, ends TEXT NOT NULL,
            state TEXT NOT NULL, payload TEXT, PRIMARY KEY (space, automation, event, planned));
         CREATE TABLE IF NOT EXISTS calendar_reads (
            space TEXT NOT NULL, source TEXT NOT NULL, events TEXT, from_at TEXT, to_at TEXT, read_at TEXT, tried_at TEXT,
            failing_since TEXT, error TEXT, told INTEGER, secret TEXT, PRIMARY KEY (space, source));
         CREATE TABLE IF NOT EXISTS calendar_marks (
            space TEXT NOT NULL, automation TEXT NOT NULL, events TEXT NOT NULL, from_at TEXT NOT NULL, to_at TEXT NOT NULL,
            read_at TEXT NOT NULL, PRIMARY KEY (space, automation));",
    )?;
    Ok(())
}

/// Chaque source de l’espace est à relire.
pub(in crate::automations) fn reread_all(db: &Connection, space: &str) -> AppResult<usize> {
    Ok(db.execute(
        "UPDATE calendar_reads SET tried_at = NULL WHERE space = ?1",
        params![space],
    )?)
}

/// Inscrit la source si elle ne l’est pas.
pub(in crate::automations) fn add_read(db: &Connection, space: &str, source: &str) -> AppResult<usize> {
    Ok(db.execute(
        "INSERT OR IGNORE INTO calendar_reads (space, source) VALUES (?1, ?2)",
        params![space, source],
    )?)
}

/// Une lecture réussie remplace la précédente.
pub(in crate::automations) fn save_read(db: &Connection, space: &str, source: &str, events: &[Event], (from, to): (DateTime<Utc>, DateTime<Utc>), now: DateTime<Utc>, secret: Option<String>) -> AppResult<usize> {
    Ok(db.execute(
        "UPDATE calendar_reads SET events = ?3, from_at = ?4, to_at = ?5, read_at = ?6, tried_at = ?6, failing_since = NULL, error = NULL, told = 0, secret = ?7 WHERE space = ?1 AND source = ?2",
        params![space, source, raw_events(events), iso(from), iso(to), iso(now), secret],
    )?)
}

/// Une lecture en échec garde la dernière réussie.
pub(in crate::automations) fn save_failed_read(db: &Connection, space: &str, source: &str, now: DateTime<Utc>, error: &str) -> AppResult<usize> {
    Ok(db.execute(
        "UPDATE calendar_reads SET tried_at = ?3, failing_since = COALESCE(failing_since, ?3), error = ?4 WHERE space = ?1 AND source = ?2",
        params![space, source, iso(now), error],
    )?)
}

/// Note la panne comme dite ; 1 pour le seul qui l’a notée.
pub(in crate::automations) fn set_told(db: &Connection, space: &str, source: &str) -> AppResult<usize> {
    Ok(db.execute(
        "UPDATE calendar_reads SET told = 1 WHERE space = ?1 AND source = ?2 AND told IS NOT 1",
        params![space, source],
    )?)
}

pub(in crate::automations) fn departed(db: &Connection, space: &str, id: &str) -> AppResult<Departed> {
    let mut statement = db.prepare("SELECT event, planned FROM automation_departures WHERE space = ?1 AND automation = ?2")?;
    let rows = statement.query_map(params![space, id], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(in crate::automations) fn insert(db: &Connection, space: &str, id: &str, event: &str, planned: DateTime<Utc>, ends: DateTime<Utc>, state: &str, payload: &Value) -> AppResult<bool> {
    Ok(db.execute(
        "INSERT OR IGNORE INTO automation_departures (space, automation, event, planned, ends, state, payload) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![space, id, event, iso(planned), iso(ends), state, payload.to_string()],
    )? == 1)
}

/// Le plus ancien départ en attente : `(rendez-vous, instant prévu, contenu)`.
pub(in crate::automations) fn next_due(db: &Connection, space: &str, id: &str) -> AppResult<Option<(String, String, Option<String>)>> {
    Ok(db
        .query_row(
            "SELECT event, planned, payload FROM automation_departures WHERE space = ?1 AND automation = ?2 AND state = 'due' ORDER BY planned, event LIMIT 1",
            params![space, id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, Option<String>>(2)?)),
        )
        .optional()?)
}

/// Ce départ ne partira pas.
pub(in crate::automations) fn set_stale(db: &Connection, space: &str, id: &str, event: &str, planned: &str) -> AppResult<usize> {
    Ok(db.execute(
        "UPDATE automation_departures SET state = 'stale' WHERE space = ?1 AND automation = ?2 AND event = ?3 AND planned = ?4",
        params![space, id, event, planned],
    )?)
}

/// Écrit « parti » ; vrai pour le seul qui l’a pris.
pub(in crate::automations) fn set_started(db: &Connection, space: &str, id: &str, event: &str, planned: &str) -> AppResult<bool> {
    Ok(db.execute(
        "UPDATE automation_departures SET state = 'started' WHERE space = ?1 AND automation = ?2 AND event = ?3 AND planned = ?4 AND state = 'due'",
        params![space, id, event, planned],
    )? == 1)
}

/// Nombre de départs en attente.
pub(in crate::automations) fn count_due(db: &Connection, space: &str, id: &str) -> AppResult<i64> {
    Ok(db.query_row(
        "SELECT COUNT(*) FROM automation_departures WHERE space = ?1 AND automation = ?2 AND state = 'due'",
        params![space, id],
        |row| row.get(0),
    )?)
}

/// Retire les départs en attente.
pub(in crate::automations) fn drop_due_departures(db: &Connection, space: &str, id: &str) -> AppResult<usize> {
    Ok(db.execute(
        "DELETE FROM automation_departures WHERE space = ?1 AND automation = ?2 AND state = 'due'",
        params![space, id],
    )?)
}

/// Retire tous les départs.
pub(in crate::automations) fn drop_departures(db: &Connection, space: &str, id: &str) -> AppResult<usize> {
    Ok(db.execute(
        "DELETE FROM automation_departures WHERE space = ?1 AND automation = ?2",
        params![space, id],
    )?)
}

/// Retire les départs finis depuis longtemps.
pub(in crate::automations) fn drop_old_departures(db: &Connection, space: &str, before: &str) -> AppResult<usize> {
    Ok(db.execute(
        "DELETE FROM automation_departures WHERE space = ?1 AND ends < ?2 AND state != 'due'",
        params![space, before],
    )?)
}

/// Le repère d’agenda d’une automatisation.
pub(in crate::automations) fn mark_of(db: &Connection, space: &str, id: &str) -> AppResult<Option<Seen>> {
    Ok(db
        .query_row(
            "SELECT events, from_at, to_at, read_at FROM calendar_marks WHERE space = ?1 AND automation = ?2",
            params![space, id],
            |row| {
                let events: String = row.get(0)?;
                Ok((events, parsed(row.get(1)?), parsed(row.get(2)?), parsed(row.get(3)?)))
            },
        )
        .optional()?
        .and_then(|(events, from, to, at)| Some(Seen { events: stored_events(&events), from: from?, to: to?, at: at? })))
}

/// Remplace le repère.
pub(in crate::automations) fn save_mark(db: &Connection, space: &str, id: &str, seen: &Seen) -> AppResult<usize> {
    Ok(db.execute(
        "INSERT OR REPLACE INTO calendar_marks (space, automation, events, from_at, to_at, read_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![space, id, raw_events(&seen.events), iso(seen.from), iso(seen.to), iso(seen.at)],
    )?)
}

/// Retire le repère.
pub(in crate::automations) fn drop_mark(db: &Connection, space: &str, id: &str) -> AppResult<usize> {
    Ok(db.execute(
        "DELETE FROM calendar_marks WHERE space = ?1 AND automation = ?2",
        params![space, id],
    )?)
}
