//! La base de l’espace et les migrations des modules : ce que `space_db` y lit et écrit.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::Path;

use rusqlite::types::Value as SqlValue;
use rusqlite::{params, Connection, OptionalExtension, Statement};
use serde_json::{json, Value};

use crate::kernel::error::AppResult;
use crate::kernel::sql::quoted;

pub(in crate::space) fn statement<'a>(db: &'a Connection, sql: &str) -> rusqlite::Result<Statement<'a>> {
    db.prepare(sql)
}

pub(in crate::space) fn change(statement: &mut Statement<'_>, parameters: &[SqlValue]) -> rusqlite::Result<usize> {
    statement.execute(rusqlite::params_from_iter(parameters.iter()))
}

/// Noms des fichiers d’un dossier ; `None` s’il ne se lit pas.
pub(in crate::space) fn file_names(folder: &Path) -> Option<Vec<String>> {
    let entries = fs::read_dir(folder).ok()?;
    Some(entries.flatten().filter_map(|entry| entry.file_name().into_string().ok()).collect())
}

pub(in crate::space) fn is_folder(path: &Path) -> bool {
    path.is_dir()
}

pub(in crate::space) fn migration_sql(path: &Path) -> io::Result<String> {
    fs::read_to_string(path)
}

pub(in crate::space) fn remove_module_files(folder: &Path) -> io::Result<()> {
    fs::remove_dir_all(folder)
}

/// Les migrations passées : (module, fichier).
pub(in crate::space) fn all_applied(db: &Connection) -> AppResult<HashSet<(String, String)>> {
    let mut statement = db.prepare("SELECT module, name FROM _alfred_migrations")?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// `None` : jamais passée ; `Some(None)` : passée avant les empreintes. Une base occupée est une erreur.
pub(in crate::space) fn recorded_checksum(db: &Connection, module: &str, file: &str) -> AppResult<Option<Option<String>>> {
    Ok(db
        .query_row("SELECT checksum FROM _alfred_migrations WHERE module = ?1 AND name = ?2", params![module, file], |row| row.get(0))
        .optional()?)
}

pub(in crate::space) fn adopt_checksum(db: &Connection, module: &str, file: &str, checksum: &str) -> AppResult<()> {
    db.execute("UPDATE _alfred_migrations SET checksum = ?3 WHERE module = ?1 AND name = ?2", params![module, file, checksum])?;
    Ok(())
}

pub(in crate::space) fn record_applied(db: &Connection, module: &str, file: &str, checksum: &str) -> AppResult<()> {
    db.execute(
        "INSERT INTO _alfred_migrations (module, name, applied_at, checksum) VALUES (?1, ?2, ?3, ?4)",
        params![module, file, crate::kernel::app_db::now(), checksum],
    )?;
    Ok(())
}

pub(in crate::space) fn forget_migrations(db: &Connection, module: &str) -> AppResult<()> {
    db.execute("DELETE FROM _alfred_migrations WHERE module = ?1", params![module])?;
    Ok(())
}

pub(in crate::space) fn begin(db: &Connection) -> AppResult<()> {
    db.execute_batch("BEGIN;")?;
    Ok(())
}

pub(in crate::space) fn run_script(db: &Connection, sql: &str) -> rusqlite::Result<()> {
    db.execute_batch(sql)
}

pub(in crate::space) fn commit(db: &Connection) -> AppResult<()> {
    db.execute_batch("COMMIT;")?;
    Ok(())
}

pub(in crate::space) fn rollback(db: &Connection) {
    let _ = db.execute_batch("ROLLBACK;");
}

/// Nom et SQL de chaque table des modules.
pub(in crate::space) fn user_tables(db: &Connection) -> AppResult<Vec<(String, Option<String>)>> {
    let mut statement = db.prepare(
        "SELECT name, sql FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE '\\_alfred\\_%' ESCAPE '\\' ORDER BY name",
    )?;
    let tables = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.filter_map(Result::ok).collect();
    Ok(tables)
}

pub(in crate::space) fn table_names(db: &Connection) -> AppResult<Vec<String>> {
    let mut statement = db.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
    let names = statement.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?;
    Ok(names)
}

pub(in crate::space) fn columns(db: &Connection, table: &str) -> AppResult<Vec<Value>> {
    let mut statement = db.prepare(&format!("PRAGMA table_info({})", quoted(table)))?;
    let columns = statement
        .query_map([], |row| {
            Ok(json!({
                "name": row.get::<_, String>(1)?,
                "type": row.get::<_, String>(2)?,
                "notNull": row.get::<_, i64>(3)? != 0,
                "primaryKey": row.get::<_, i64>(5)? != 0,
            }))
        })?
        .filter_map(Result::ok)
        .collect();
    Ok(columns)
}

/// Zéro pour une table qui ne se lit pas.
pub(in crate::space) fn row_count(db: &Connection, table: &str) -> i64 {
    db.query_row(&format!("SELECT count(*) FROM {}", quoted(table)), [], |row| row.get(0)).unwrap_or_default()
}

pub(in crate::space) fn drop_table(db: &Connection, table: &str) -> AppResult<()> {
    db.execute_batch(&format!("DROP TABLE IF EXISTS {};", quoted(table)))?;
    Ok(())
}
