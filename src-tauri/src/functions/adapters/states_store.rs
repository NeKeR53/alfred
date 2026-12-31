//! La base des états gardés (`states_disk.rs`), `<espace>/.alfred/etats.sqlite`.

use std::collections::HashMap;
use std::path::Path;

use rusqlite::{params, Connection};

use crate::functions::states_disk::{instance_of, Row};
use crate::kernel::error::AppResult;

/// Ouvre la base du dossier, créée au besoin avec ses tables.
pub(in crate::functions) fn open(dir: &Path, file: &str) -> AppResult<Connection> {
    std::fs::create_dir_all(dir)?;
    let connection = Connection::open(dir.join(file))?;
    connection.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         CREATE TABLE IF NOT EXISTS entries (
           key TEXT PRIMARY KEY,
           module TEXT NOT NULL,
           client TEXT NOT NULL DEFAULT '',
           instance TEXT NOT NULL DEFAULT '',
           version TEXT NOT NULL DEFAULT '',
           value TEXT NOT NULL,
           at INTEGER NOT NULL,
           checked INTEGER
         );
         CREATE INDEX IF NOT EXISTS entries_module ON entries (module);
         CREATE TABLE IF NOT EXISTS overrides (name TEXT PRIMARY KEY, max_age INTEGER NOT NULL);",
    )?;
    Ok(connection)
}

/// Les lignes gardées ; `key` y est la clé telle que rangée, sans le chemin de l’espace.
pub(in crate::functions) fn entries(connection: &Connection) -> AppResult<Vec<Row>> {
    let mut statement = connection.prepare("SELECT key, module, client, version, value, at, checked FROM entries")?;
    let found = statement.query_map([], |row| {
        Ok(Row {
            key: row.get(0)?,
            module: row.get(1)?,
            client: row.get(2)?,
            version: row.get(3)?,
            value: row.get(4)?,
            at: row.get::<_, i64>(5)?.max(0) as u64,
            checked: row.get::<_, Option<i64>>(6)?.map(|at| at.max(0) as u64),
        })
    })?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

/// Efface ces clés en une transaction.
pub(in crate::functions) fn delete(connection: &Connection, keys: &[String]) -> AppResult<()> {
    let transaction = connection.unchecked_transaction()?;
    for stored in keys {
        transaction.execute("DELETE FROM entries WHERE key = ?1", [stored])?;
    }
    transaction.commit()?;
    Ok(())
}

pub(in crate::functions) fn overrides(connection: &Connection) -> AppResult<HashMap<String, u64>> {
    let mut statement = connection.prepare("SELECT name, max_age FROM overrides")?;
    let found = statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)))?;
    Ok(found.filter_map(Result::ok).map(|(name, seconds)| (name, seconds.max(0) as u64)).collect())
}

/// Écrit (`Some`) ou efface (`None`) chaque clé, en une transaction.
pub(in crate::functions) fn write(connection: &Connection, rows: &[(String, Option<Row>)]) -> rusqlite::Result<()> {
    let transaction = connection.unchecked_transaction()?;
    for (stored, row) in rows {
        match row {
            Some(row) => {
                transaction.execute(
                    "INSERT INTO entries (key, module, client, instance, version, value, at, checked)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                     ON CONFLICT (key) DO UPDATE SET module = ?2, client = ?3, instance = ?4, version = ?5, value = ?6,
                       at = ?7, checked = ?8",
                    params![
                        stored,
                        row.module,
                        row.client,
                        instance_of(&row.key).unwrap_or_default(),
                        row.version,
                        row.value,
                        row.at as i64,
                        row.checked.map(|at| at as i64)
                    ],
                )?;
            }
            None => {
                transaction.execute("DELETE FROM entries WHERE key = ?1", [stored])?;
            }
        }
    }
    transaction.commit()
}

pub(in crate::functions) fn delete_module(connection: &Connection, module: &str) -> rusqlite::Result<usize> {
    connection.execute("DELETE FROM entries WHERE module = ?1", [module])
}

pub(in crate::functions) fn delete_client(connection: &Connection, client: &str) -> rusqlite::Result<usize> {
    connection.execute("DELETE FROM entries WHERE client = ?1", [client])
}

pub(in crate::functions) fn delete_account(connection: &Connection, client: &str, instance: &str) -> rusqlite::Result<usize> {
    connection.execute("DELETE FROM entries WHERE client = ?1 AND instance = ?2", [client, instance])
}

/// `None` : l’âge choisi est retiré.
pub(in crate::functions) fn set_override(connection: &Connection, name: &str, seconds: Option<u64>) -> AppResult<()> {
    match seconds {
        Some(seconds) => connection.execute(
            "INSERT INTO overrides (name, max_age) VALUES (?1, ?2) ON CONFLICT (name) DO UPDATE SET max_age = ?2",
            params![name, seconds as i64],
        )?,
        None => connection.execute("DELETE FROM overrides WHERE name = ?1", [name])?,
    };
    Ok(())
}
