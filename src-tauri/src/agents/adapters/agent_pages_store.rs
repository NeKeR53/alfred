//! La base de l’agent d’une page (base d’Alfred) : `agent_page_specs`, et la référence de page des conversations.

use rusqlite::{params, Connection, OptionalExtension};

use crate::kernel::error::AppResult;

/// (module, page, agent écrit en JSON) de la conversation.
pub(in crate::agents) fn spec_of(db: &Connection, conversation: &str, space: &str) -> AppResult<Option<(String, String, String)>> {
    Ok(db
        .query_row(
            "SELECT module, page, spec FROM agent_page_specs WHERE conversation = ?1 AND space = ?2",
            [conversation, space],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?)
}

/// Rend 0 si la conversation a déjà son agent.
pub(in crate::agents) fn insert_spec(db: &Connection, conversation: &str, space: &str, module: &str, page: &str, spec: &str) -> AppResult<usize> {
    Ok(db.execute(
        "INSERT OR IGNORE INTO agent_page_specs (conversation, space, module, page, spec) VALUES (?1, ?2, ?3, ?4, ?5)",
        [conversation, space, module, page, spec],
    )?)
}

pub(in crate::agents) fn replace_spec(db: &Connection, conversation: &str, space: &str, module: &str, page: &str, spec: &str) -> AppResult<()> {
    db.execute(
        "INSERT OR REPLACE INTO agent_page_specs (conversation, space, module, page, spec) VALUES (?1, ?2, ?3, ?4, ?5)",
        [conversation, space, module, page, spec],
    )?;
    Ok(())
}

pub(in crate::agents) fn copy_spec(db: &Connection, from: &str, to: &str) -> AppResult<()> {
    db.execute(
        "INSERT OR IGNORE INTO agent_page_specs (conversation, space, module, page, spec)
         SELECT ?2, space, module, page, spec FROM agent_page_specs WHERE conversation = ?1",
        [from, to],
    )?;
    Ok(())
}

pub(in crate::agents) fn conversations_of(db: &Connection, space: &str, module: &str, page: &str) -> AppResult<Vec<String>> {
    let mut statement =
        db.prepare("SELECT conversation FROM agent_page_specs WHERE space = ?1 AND module = ?2 AND page = ?3")?;
    let rows = statement.query_map([space, module, page], |row| row.get::<_, String>(0))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub(in crate::agents) fn latest_spec(db: &Connection, space: &str, module: &str, page: &str) -> AppResult<Option<String>> {
    Ok(db
        .query_row(
            "SELECT spec FROM agent_page_specs WHERE space = ?1 AND module = ?2 AND page = ?3 ORDER BY rowid DESC LIMIT 1",
            [space, module, page],
            |row| row.get(0),
        )
        .optional()?)
}

/// Les références de page d’origine des conversations d’agent de cet espace.
pub(in crate::agents) fn origin_references(db: &Connection, space: &str) -> AppResult<Vec<String>> {
    let mut statement = db.prepare(
        "SELECT DISTINCT json_extract(data, '$.origin.reference') FROM conversations
         WHERE space = ?1 AND json_extract(data, '$.origin.agent') = 1",
    )?;
    let rows = statement.query_map([space], |row| row.get::<_, Option<String>>(0))?;
    Ok(rows.filter_map(Result::ok).flatten().collect())
}

pub(in crate::agents) fn rename_origin(db: &Connection, space: &str, reference: &str, next: &str) -> AppResult<()> {
    db.execute(
        "UPDATE conversations SET data = json_set(data, '$.origin.reference', ?3),
                header = json_set(header, '$.origin.reference', ?3)
         WHERE space = ?1 AND json_extract(data, '$.origin.reference') = ?2 AND json_extract(data, '$.origin.agent') = 1",
        [space, reference, next],
    )?;
    Ok(())
}

/// Les pages agent du module `source` passent à `target`. Une ligne déjà prise ne bouge pas.
pub(in crate::agents) fn move_module(db: &Connection, space: &str, source: &str, target: &str) -> AppResult<()> {
    db.execute(
        "UPDATE agent_page_specs SET module = ?2, page = ?2 || substr(page, length(?1) + 1) WHERE module = ?1 AND space = ?3",
        params![source, target, space],
    )?;
    Ok(())
}
