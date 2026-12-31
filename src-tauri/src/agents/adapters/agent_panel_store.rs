//! Les lectures du panneau d’un agent (`agent_panel.rs`) : échanges de l’espace et tours des conversations.

use rusqlite::{params, Connection};

use crate::kernel::error::AppResult;

pub(in crate::agents) fn has_table(db: &Connection, name: &str) -> AppResult<bool> {
    Ok(db.prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1")?.exists([name])?)
}

/// Les tâches de la délégation portent-elles un agent ?
pub(in crate::agents) fn tasks_name_agents(db: &Connection) -> AppResult<bool> {
    Ok(db.prepare("SELECT 1 FROM pragma_table_info('_alfred_agent_tasks') WHERE name = 'agent'")?.exists([])?)
}

/// (identifiant, agent, but, état, date) des tâches confiées.
pub(in crate::agents) fn confided(db: &Connection, agent: &str, limit: i64) -> AppResult<Vec<(String, String, String, String, i64)>> {
    let mut statement = db.prepare(
        "SELECT id, agent, goal, status, created_at FROM _alfred_agent_tasks
         WHERE agent IS NOT NULL AND agent <> '' AND (?1 = 'alfred' OR agent = ?1)
         ORDER BY created_at DESC LIMIT ?2",
    )?;
    let rows = statement.query_map(params![agent, limit], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// (identifiant, de, vers, texte, état ou contenu, date).
pub(in crate::agents) type Exchange = (String, String, String, String, String, i64);

/// Demandes de mission : (identifiant, de, vers, mission, état, date).
pub(in crate::agents) fn missions(db: &Connection, agent: &str, limit: i64) -> AppResult<Vec<Exchange>> {
    let mut statement = db.prepare(
        "SELECT id, from_agent, to_agent, mission, status, created_at FROM _alfred_agent_missions
         WHERE ?1 = 'alfred' OR from_agent = ?1 OR to_agent = ?1 ORDER BY created_at DESC LIMIT ?2",
    )?;
    let rows = statement.query_map(params![agent, limit], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Messages entre agents : (identifiant, genre, de, vers, texte, date).
pub(in crate::agents) fn traces(db: &Connection, agent: &str, limit: i64) -> AppResult<Vec<Exchange>> {
    let mut statement = db.prepare(
        "SELECT id, kind, from_agent, to_agent, text, at FROM _alfred_agent_traces
         WHERE kind IN ('question', 'information', 'answer') AND (from_agent = ?1 OR to_agent = ?1)
         ORDER BY at DESC LIMIT ?2",
    )?;
    let rows = statement.query_map(params![agent, limit], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// (début, fin, état, jetons lus, jetons écrits) d’un tour.
pub(in crate::agents) type Turn = (Option<i64>, Option<i64>, Option<String>, Option<i64>, Option<i64>);

/// Les tours de cet agent commencés depuis `since`. Le moteur JSON de SQLite les lit sans charger chaque
/// conversation en mémoire ici.
pub(in crate::agents) fn turns(db: &Connection, space: &str, since_text: &str, agent: &str, since: i64) -> AppResult<Vec<Turn>> {
    let mut statement = db.prepare(
        "SELECT json_extract(t.value, '$.startedAt'), json_extract(t.value, '$.endedAt'), json_extract(t.value, '$.status'),
                json_extract(t.value, '$.usage.input'), json_extract(t.value, '$.usage.output')
         FROM conversations c, json_each(c.data, '$.turns') t
         WHERE c.space = ?1 AND c.updated_at >= ?2
           AND coalesce(json_extract(c.data, '$.agent'), 'alfred') = ?3
           AND json_extract(t.value, '$.startedAt') >= ?4",
    )?;
    let rows = statement.query_map(params![space, since_text, agent, since], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}
