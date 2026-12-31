//! La base de l’espace et les migrations des modules : ce que `space_db` y lit et écrit.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::Path;

use base64::Engine;
use rusqlite::types::{Value as SqlValue, ValueRef};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};

use crate::kernel::error::{AppError, AppResult};
use crate::kernel::sql::quoted;
use crate::space::api::SqlParam;

/// Ce que SQLite a dit d’une requête refusée.
pub(in crate::space) struct Failure {
    pub text: String,
    /// Arrêtée en cours de route par la surveillance posée avec [`watch`].
    pub interrupted: bool,
}

impl From<rusqlite::Error> for Failure {
    fn from(error: rusqlite::Error) -> Self {
        Self { text: error.to_string(), interrupted: error.sqlite_error_code() == Some(rusqlite::ErrorCode::OperationInterrupted) }
    }
}

pub(in crate::space) enum RowsError {
    Query(Failure),
    /// Une valeur d’une ligne ne se lit pas.
    Value(AppError),
}

/// Une requête compilée.
pub(in crate::space) struct Statement<'a>(rusqlite::Statement<'a>);

pub(in crate::space) fn statement<'a>(db: &'a Connection, sql: &str) -> Result<Statement<'a>, Failure> {
    Ok(Statement(db.prepare(sql)?))
}

impl Statement<'_> {
    pub(in crate::space) fn readonly(&self) -> bool {
        self.0.readonly()
    }

    /// Rend des lignes : une lecture, ou une écriture avec `RETURNING`.
    pub(in crate::space) fn reads(&self) -> bool {
        self.0.readonly() || self.0.column_count() > 0
    }

    /// Les lignes ; `None` s’il y en a plus de `most`.
    pub(in crate::space) fn rows(&mut self, parameters: &[SqlParam], most: usize) -> Result<Option<Vec<Value>>, RowsError> {
        let query = |error: rusqlite::Error| RowsError::Query(error.into());
        let names: Vec<String> = self.0.column_names().iter().map(|name| name.to_string()).collect();
        let mut rows = self.0.query(rusqlite::params_from_iter(parameters.iter().map(sql_value))).map_err(query)?;
        let mut result = Vec::new();
        while let Some(row) = rows.next().map_err(query)? {
            if result.len() >= most {
                return Ok(None);
            }
            let mut object = Map::new();
            for (index, name) in names.iter().enumerate() {
                object.insert(name.clone(), from_sql(row.get_ref(index).map_err(|error| RowsError::Value(error.into()))?));
            }
            result.push(Value::Object(object));
        }
        Ok(Some(result))
    }

    pub(in crate::space) fn change(&mut self, parameters: &[SqlParam]) -> Result<usize, Failure> {
        Ok(self.0.execute(rusqlite::params_from_iter(parameters.iter().map(sql_value)))?)
    }
}

fn sql_value(value: &SqlParam) -> SqlValue {
    match value {
        SqlParam::Null => SqlValue::Null,
        SqlParam::Integer(number) => SqlValue::Integer(*number),
        SqlParam::Real(number) => SqlValue::Real(*number),
        SqlParam::Text(text) => SqlValue::Text(text.clone()),
        SqlParam::Blob(bytes) => SqlValue::Blob(bytes.clone()),
    }
}

fn from_sql(value: ValueRef<'_>) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(number) => json!(number),
        ValueRef::Real(number) => json!(number),
        ValueRef::Text(text) => Value::String(String::from_utf8_lossy(text).to_string()),
        ValueRef::Blob(bytes) => Value::String(base64::engine::general_purpose::STANDARD.encode(bytes)),
    }
}

/// Demande `stop` toutes les `every` opérations de SQLite : `true` arrête la requête.
pub(in crate::space) fn watch(db: &Connection, every: i32, stop: Option<Box<dyn FnMut() -> bool + Send>>) {
    db.progress_handler(every, stop);
}

pub(in crate::space) fn last_id(db: &Connection) -> i64 {
    db.last_insert_rowid()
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

pub(in crate::space) fn run_script(db: &Connection, sql: &str) -> Result<(), Failure> {
    Ok(db.execute_batch(sql)?)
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
