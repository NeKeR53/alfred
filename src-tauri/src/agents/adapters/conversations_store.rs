//! La table `conversations` (base d’Alfred), sans rien décider.

use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde_json::Value;

use crate::kernel::app_db;
use crate::kernel::error::AppResult;

/// Enregistre une conversation et son en-tête.
pub(in crate::agents) fn save(db: &Connection, id: &str, space: &str, text: &str, header: &str) -> AppResult<()> {
    db.execute(
        "INSERT INTO conversations (id, space, updated_at, data, header) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (id) DO UPDATE SET updated_at = excluded.updated_at, data = excluded.data, header = excluded.header",
        params![id, space, app_db::now(), text, header],
    )?;
    Ok(())
}

/// En-têtes des conversations de l’espace, la plus récente d’abord. Ils sont lus seuls : avant, la liste relisait et
/// découpait le texte entier de chaque conversation (jusqu’à 8 Mo chacune), et la base restait prise d’autant, ce qui
/// faisait attendre l’ouverture d’une conversation de page. Une ligne sans en-tête (d’avant, ou écrite ailleurs) a le
/// sien calculé une fois.
pub(in crate::agents) fn list(db: &Connection, space: &str) -> AppResult<Vec<Value>> {
    db.execute(
        "UPDATE conversations SET header = json_remove(data, '$.turns') WHERE space = ?1 AND header IS NULL",
        params![space],
    )?;
    let mut statement =
        db.prepare("SELECT header FROM conversations WHERE space = ?1 AND header IS NOT NULL ORDER BY updated_at DESC")?;
    let rows = statement.query_map(params![space], |row| row.get::<_, String>(0))?;
    Ok(rows.filter_map(Result::ok).filter_map(|text| serde_json::from_str(&text).ok()).collect())
}

/// Le texte entier de la conversation.
pub(in crate::agents) fn data(db: &Connection, id: &str) -> AppResult<Option<String>> {
    Ok(db.query_row("SELECT data FROM conversations WHERE id = ?1", [id], |row| row.get(0)).optional()?)
}

pub(in crate::agents) fn header(db: &Connection, id: &str) -> AppResult<Option<String>> {
    Ok(db
        .query_row("SELECT COALESCE(header, json_remove(data, '$.turns')) FROM conversations WHERE id = ?1", [id], |row| row.get(0))
        .optional()?)
}

pub(in crate::agents) fn delete(db: &Connection, id: &str) -> AppResult<()> {
    db.execute("DELETE FROM conversations WHERE id = ?1", params![id])?;
    Ok(())
}

/// Donne le mode `mode` aux conversations limitées à leur dossier, des agents `free` et des délégués `delegates`
/// (listes JSON), et des passages d’automatisation.
pub(in crate::agents) fn lift_workspace_limits(db: &Connection, space: &str, mode: &str, free: &str, delegates: &str) -> AppResult<()> {
    db.execute(
        "UPDATE conversations
         SET data = json_set(data, '$.autonomy', ?2), header = CASE WHEN header IS NULL THEN NULL ELSE json_set(header, '$.autonomy', ?2) END
         WHERE space = ?1 AND json_extract(data, '$.autonomy') = 'workspace' AND COALESCE(json_extract(data, '$.origin.agent'), 0) = 0
           AND json_extract(data, '$.module') IS NULL
           AND (json_extract(data, '$.agent') IN (SELECT value FROM json_each(?3)) OR id IN (SELECT value FROM json_each(?4)) OR id LIKE 'auto-%')",
        params![space, mode, free, delegates],
    )?;
    Ok(())
}

pub(in crate::agents) fn set_date(db: &Connection, id: &str, date: &str) -> AppResult<()> {
    db.execute("UPDATE conversations SET updated_at = ?2 WHERE id = ?1", params![id, date])?;
    Ok(())
}

/// Remplace le texte et l’en-tête sans changer la date.
pub(in crate::agents) fn set_content(db: &Connection, id: &str, text: &str, header: &str) -> AppResult<()> {
    db.execute("UPDATE conversations SET data = ?2, header = ?3 WHERE id = ?1", params![id, text, header])?;
    Ok(())
}

/// Les fils non archivés qui dépassent `turns` tours, `bytes` octets, ou commencent avant `since`. SQLite compte, sans
/// découper leur texte ici.
pub(in crate::agents) fn threads_over(db: &Connection, space: &str, turns: i64, bytes: i64, since: i64) -> AppResult<Vec<String>> {
    let mut statement = db.prepare(
        "SELECT id FROM conversations
         WHERE space = ?1 AND json_extract(COALESCE(header, data), '$.thread') = 1
           AND COALESCE(json_extract(COALESCE(header, data), '$.archived'), 0) = 0
           AND (json_array_length(data, '$.turns') > ?2 OR length(CAST(data AS BLOB)) > ?3
                OR json_extract(data, '$.turns[0].startedAt') < ?4)",
    )?;
    let rows = statement.query_map(params![space, turns, bytes, since], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// (identifiant, en-tête) des archives qui ont des échanges pas encore notés.
pub(in crate::agents) fn unnoted_archives(db: &Connection, space: &str) -> AppResult<Vec<(String, String)>> {
    let mut statement = db.prepare(
        "SELECT id, header FROM conversations WHERE space = ?1 AND json_extract(header, '$.archive.of') IS NOT NULL
         AND COALESCE(json_extract(header, '$.archive.noted'), 0) < json_extract(header, '$.archive.turns')",
    )?;
    let rows = statement.query_map([space], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub(in crate::agents) fn set_noted(db: &Connection, id: &str, turns: i64) -> AppResult<()> {
    db.execute(
        "UPDATE conversations SET data = json_set(data, '$.archive.noted', ?2), header = json_set(header, '$.archive.noted', ?2) WHERE id = ?1",
        params![id, turns],
    )?;
    Ok(())
}

/// Le texte entier de la conversation, si elle est dans cet espace.
pub(in crate::agents) fn data_in(db: &Connection, id: &str, space: &str) -> AppResult<Option<String>> {
    Ok(db.query_row("SELECT data FROM conversations WHERE id = ?1 AND space = ?2", [id, space], |row| row.get(0)).optional()?)
}

/// Identifiant, en-tête et contenu des conversations de l’espace dont le dernier tour est « en cours ».
pub(in crate::agents) fn running(db: &Connection, space: &str) -> AppResult<Vec<(String, String, String)>> {
    let mut statement = db.prepare(
        "SELECT id, header, data FROM conversations WHERE space = ?1 AND header IS NOT NULL AND json_extract(header, '$.lastStatus') = 'running' ORDER BY updated_at",
    )?;
    let rows = statement.query_map(params![space], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?.collect::<Result<_, _>>()?;
    Ok(rows)
}

/// Une transaction qui retient l’écriture dès son début : rien n’entre entre sa relecture et ses écritures.
pub(in crate::agents) fn begin_write(db: &mut Connection) -> AppResult<Transaction<'_>> {
    Ok(db.transaction_with_behavior(TransactionBehavior::Immediate)?)
}
