//! La table des traces entre agents (base de l’espace), sans rien décider.

use rusqlite::{params, Connection};

use crate::kernel::error::AppResult;
use crate::kernel::space::Space;

/// La base de l’espace, avec sa table à jour.
pub(in crate::agents) fn open(space: &Space) -> AppResult<Connection> {
    let db = space.open_database()?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS _alfred_agent_traces (
           id TEXT PRIMARY KEY, at INTEGER NOT NULL, kind TEXT NOT NULL, from_agent TEXT NOT NULL, to_agent TEXT NOT NULL,
           text TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS _alfred_agent_traces_at ON _alfred_agent_traces (at);",
    )?;
    // D’où vient la trace (AP-66), la conversation d’une question et sa forme dite (AP-159) : absentes des bases d’avant.
    for column in ["source", "conversation", "say"] {
        let probe = format!("SELECT {column} FROM _alfred_agent_traces LIMIT 0");
        if db.prepare(&probe).is_err() {
            if let Err(error) = db.execute_batch(&format!("ALTER TABLE _alfred_agent_traces ADD COLUMN {column} TEXT;")) {
                // Une autre lecture a pu l’ajouter entre-temps.
                db.prepare(&probe).map_err(|_| error)?;
            }
        }
    }
    Ok(db)
}

/// Une trace à écrire.
pub(in crate::agents) struct Entry<'a> {
    pub id: &'a str,
    pub at: i64,
    pub kind: &'a str,
    pub from: &'a str,
    pub to: &'a str,
    pub text: &'a str,
    pub source: Option<&'a str>,
    /// La conversation où la question attend sa réponse (AP-159).
    pub conversation: Option<&'a str>,
}

/// Écrit la trace et ne garde que les `kept` plus récentes.
pub(in crate::agents) fn write(db: &Connection, entry: &Entry<'_>, kept: i64) -> AppResult<()> {
    let Entry { id, at, kind, from, to, text, source, conversation } = entry;
    db.execute(
        "INSERT INTO _alfred_agent_traces (id, at, kind, from_agent, to_agent, text, source, conversation)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![id, at, kind, from, to, text, source, conversation],
    )?;
    db.execute(
        "DELETE FROM _alfred_agent_traces WHERE id NOT IN (SELECT id FROM _alfred_agent_traces ORDER BY at DESC LIMIT ?1)",
        [kept],
    )?;
    Ok(())
}

/// (identifiant, texte, auteur, conversation) des traces de ce genre depuis `since`, de la plus ancienne à la plus récente.
pub(in crate::agents) fn since(db: &Connection, kind: &str, since: i64) -> AppResult<Vec<(String, String, String, Option<String>)>> {
    let mut statement = db.prepare(
        "SELECT id, text, from_agent, conversation FROM _alfred_agent_traces WHERE kind = ?1 AND at >= ?2 ORDER BY at",
    )?;
    let rows = statement
        .query_map(params![kind, since], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Note la forme dite d’une trace qui n’en a pas ; vrai si elle a changé.
pub(in crate::agents) fn set_said(db: &Connection, id: &str, say: &str) -> AppResult<bool> {
    Ok(db.execute("UPDATE _alfred_agent_traces SET say = ?2 WHERE id = ?1 AND say IS NULL", params![id, say])? > 0)
}

pub(in crate::agents) struct Row {
    pub id: String,
    pub at: i64,
    pub kind: String,
    pub from: String,
    pub to: String,
    pub text: String,
    pub source: Option<String>,
    pub conversation: Option<String>,
    pub say: Option<String>,
}

/// Toutes les traces, de la plus récente à la plus ancienne. Une ligne illisible garde sa place : l’appelant ne
/// s’arrête sur elle que s’il va jusqu’à elle.
pub(in crate::agents) fn newest_first(db: &Connection) -> AppResult<Vec<rusqlite::Result<Row>>> {
    let mut statement = db.prepare(
        "SELECT id, at, kind, from_agent, to_agent, text, source, conversation, say
         FROM _alfred_agent_traces ORDER BY at DESC, rowid DESC",
    )?;
    let rows = statement.query_map([], |row| {
        Ok(Row {
            id: row.get(0)?,
            at: row.get(1)?,
            kind: row.get(2)?,
            from: row.get(3)?,
            to: row.get(4)?,
            text: row.get(5)?,
            source: row.get(6)?,
            conversation: row.get(7)?,
            say: row.get(8)?,
        })
    })?;
    Ok(rows.collect())
}
