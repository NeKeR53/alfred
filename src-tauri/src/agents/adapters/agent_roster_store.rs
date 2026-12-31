//! La base des agents, sans rien décider : auteurs et rattachements (base d’Alfred), messages entre agents (base de
//! l’espace).

use rusqlite::{params, Connection, OptionalExtension};

use crate::kernel::error::AppResult;
use crate::kernel::space::Space;

pub(in crate::agents) fn create_tables(db: &Connection) -> AppResult<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS agent_roster (
           space TEXT NOT NULL, id TEXT NOT NULL, validated TEXT, created_by TEXT NOT NULL, updated_at TEXT NOT NULL,
           PRIMARY KEY (space, id));
         CREATE TABLE IF NOT EXISTS agent_bindings (conversation TEXT PRIMARY KEY, agent TEXT NOT NULL);",
    )?;
    Ok(())
}

/// Ce que la base garde de la fiche : la dernière empreinte enregistrée (ne conditionne plus rien) et l’auteur.
pub(in crate::agents) fn approval(db: &Connection, space: &Space, id: &str) -> AppResult<Option<(Option<String>, String)>> {
    Ok(db
        .query_row(
            "SELECT validated, created_by FROM agent_roster WHERE space = ?1 AND id = ?2",
            params![space.key(), id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

pub(in crate::agents) fn set_approval(db: &Connection, space: &Space, id: &str, validated: Option<&str>, created_by: &str) -> AppResult<()> {
    db.execute(
        "INSERT INTO agent_roster (space, id, validated, created_by, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (space, id) DO UPDATE SET validated = excluded.validated, created_by = excluded.created_by,
           updated_at = excluded.updated_at",
        params![space.key(), id, validated, created_by, crate::kernel::app_db::now()],
    )?;
    Ok(())
}

pub(in crate::agents) fn delete_approval(db: &Connection, space: &Space, id: &str) -> AppResult<()> {
    db.execute("DELETE FROM agent_roster WHERE space = ?1 AND id = ?2", params![space.key(), id])?;
    Ok(())
}

pub(in crate::agents) fn bound_agent(db: &Connection, conversation: &str) -> AppResult<Option<String>> {
    Ok(db.query_row("SELECT agent FROM agent_bindings WHERE conversation = ?1", [conversation], |row| row.get(0)).optional()?)
}

pub(in crate::agents) fn bind(db: &Connection, conversation: &str, agent: &str) -> AppResult<()> {
    db.execute(
        "INSERT INTO agent_bindings (conversation, agent) VALUES (?1, ?2)
         ON CONFLICT (conversation) DO UPDATE SET agent = excluded.agent",
        params![conversation, agent],
    )?;
    Ok(())
}

#[cfg(test)]
pub(in crate::agents) fn bind_once(db: &Connection, conversation: &str, agent: &str) -> AppResult<()> {
    db.execute("INSERT OR IGNORE INTO agent_bindings (conversation, agent) VALUES (?1, ?2)", params![conversation, agent])?;
    Ok(())
}

/// Autonomie du dernier fil ouvert de cet agent.
pub(in crate::agents) fn thread_autonomy(db: &Connection, space: &str, agent: &str) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT json_extract(data, '$.autonomy') FROM conversations
         WHERE space = ?1 AND json_extract(data, '$.thread') = 1 AND json_extract(data, '$.agent') = ?2
           AND COALESCE(json_extract(data, '$.archived'), 0) = 0
         ORDER BY updated_at DESC LIMIT 1",
        params![space, agent],
        |row| row.get(0),
    )
}

/// Autonomie du dernier fil ouvert d’Alfred (un fil sans agent est le sien).
pub(in crate::agents) fn alfred_thread_autonomy(db: &Connection, space: &str) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT json_extract(data, '$.autonomy') FROM conversations
         WHERE space = ?1 AND json_extract(data, '$.thread') = 1 AND COALESCE(json_extract(data, '$.agent'), 'alfred') = 'alfred'
           AND COALESCE(json_extract(data, '$.archived'), 0) = 0
         ORDER BY updated_at DESC LIMIT 1",
        [space],
        |row| row.get(0),
    )
}

pub(in crate::agents) fn lateral_db(space: &Space) -> AppResult<Connection> {
    let db = space.open_database()?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS _alfred_agent_lateral (
           id TEXT PRIMARY KEY, from_agent TEXT NOT NULL, from_conversation TEXT NOT NULL, to_agent TEXT NOT NULL,
           kind TEXT NOT NULL, text TEXT NOT NULL, reply_to TEXT, created_at INTEGER NOT NULL, status TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS _alfred_agent_lateral_pair ON _alfred_agent_lateral (created_at);",
    )?;
    Ok(db)
}

/// Messages échangés entre `a` et `b` (dans les deux sens) depuis `since`.
pub(in crate::agents) fn pair_count(db: &Connection, a: &str, b: &str, since: i64) -> AppResult<i64> {
    Ok(db.query_row(
        "SELECT count(*) FROM _alfred_agent_lateral WHERE created_at >= ?3
           AND ((from_agent = ?1 AND to_agent = ?2) OR (from_agent = ?2 AND to_agent = ?1))",
        params![a, b, since],
        |row| row.get(0),
    )?)
}

#[allow(clippy::too_many_arguments)]
pub(in crate::agents) fn insert_pending(
    db: &Connection,
    id: &str,
    from: &str,
    from_conversation: &str,
    to: &str,
    kind: &str,
    text: &str,
    reply_to: Option<&str>,
    now: i64,
) -> AppResult<()> {
    db.execute(
        "INSERT INTO _alfred_agent_lateral (id, from_agent, from_conversation, to_agent, kind, text, reply_to, created_at, status)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'pending')",
        params![id, from, from_conversation, to, kind, text, reply_to, now],
    )?;
    Ok(())
}

/// L’auteur de la question `id` posée à `to`.
pub(in crate::agents) fn asker(db: &Connection, id: &str, to: &str) -> AppResult<Option<String>> {
    Ok(db
        .query_row(
            "SELECT from_agent FROM _alfred_agent_lateral WHERE id = ?1 AND kind = 'question' AND to_agent = ?2",
            params![id, to],
            |row| row.get(0),
        )
        .optional()?)
}

/// (identifiant, de, vers, genre, texte, réponse à).
pub(in crate::agents) type Pending = (String, String, String, String, String, Option<String>);

/// Les messages en attente, hors ceux de `skip` (liste JSON).
pub(in crate::agents) fn pending(db: &Connection, skip: &str, page: i64) -> AppResult<Vec<Pending>> {
    let mut statement = db.prepare(
        "SELECT id, from_agent, to_agent, kind, text, reply_to FROM _alfred_agent_lateral
         WHERE status = 'pending' AND id NOT IN (SELECT value FROM json_each(?1))
         ORDER BY created_at, rowid LIMIT ?2",
    )?;
    let rows = statement.query_map(params![skip, page], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub(in crate::agents) fn origin_conversation(db: &Connection, id: &str) -> AppResult<Option<String>> {
    Ok(db.query_row("SELECT from_conversation FROM _alfred_agent_lateral WHERE id = ?1", [id], |row| row.get(0)).optional()?)
}

/// Le message est une information ou une réponse.
pub(in crate::agents) fn informs(db: &Connection, id: &str) -> AppResult<Option<bool>> {
    Ok(db
        .query_row("SELECT kind = 'information' OR reply_to IS NOT NULL FROM _alfred_agent_lateral WHERE id = ?1", [id], |row| {
            row.get::<_, bool>(0)
        })
        .optional()?)
}

pub(in crate::agents) fn mark_delivered(db: &Connection, id: &str) -> AppResult<()> {
    db.execute("UPDATE _alfred_agent_lateral SET status = 'delivered' WHERE id = ?1 AND status = 'pending'", [id])?;
    Ok(())
}
