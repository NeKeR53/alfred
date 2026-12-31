//! Stockage des copies : ce que `backups` lit et écrit dans la base d’un espace et dans ses copies.

use std::path::Path;
use std::time::Duration;

use base64::Engine;
use rusqlite::types::{Value as SqlValue, ValueRef};
use rusqlite::{params, Connection};
use serde_json::Value;

use crate::kernel::error::AppResult;
use crate::kernel::sql::quoted;

pub(in crate::space) type Db = Connection;

pub(in crate::space) fn count_rows(db: &Db, schema: &str, table: &str) -> AppResult<i64> {
    Ok(db.query_row(&format!("SELECT count(*) FROM {schema}.{}", quoted(table)), [], |row| row.get::<_, i64>(0))?)
}

/// Toutes les tables de la base `schema`.
pub(in crate::space) fn tables_of(db: &Db, schema: &str) -> AppResult<Vec<String>> {
    let mut statement = db.prepare(&format!("SELECT name FROM {schema}.sqlite_master WHERE type = 'table' ORDER BY rowid"))?;
    let tables: Vec<String> = statement.query_map([], |row| row.get(0))?.filter_map(Result::ok).collect();
    Ok(tables)
}

/// `VACUUM INTO` écrit une copie cohérente, même pendant que d’autres connexions écrivent.
pub(in crate::space) fn vacuum_into(db: &Db, path: &Path) -> AppResult<()> {
    db.execute("VACUUM INTO ?1", params![path.to_string_lossy()])?;
    Ok(())
}

pub(in crate::space) fn open_copy(path: &Path) -> AppResult<Db> {
    Ok(Connection::open(path)?)
}

/// L’API de sauvegarde de SQLite remplace la base page à page, sous verrou : les autres connexions de l’espace voient
/// l’ancienne base ou la nouvelle, jamais un mélange.
pub(in crate::space) fn replace_with(target: &mut Db, source: &Db) -> AppResult<()> {
    let backup = rusqlite::backup::Backup::new(source, target)?;
    backup.run_to_completion(256, Duration::from_millis(5), None)?;
    Ok(())
}

/// La copie devient la base `copie` de cette connexion.
pub(in crate::space) fn attach_copy(db: &Db, path: &Path) -> AppResult<()> {
    db.execute("ATTACH DATABASE ?1 AS copie", params![path.to_string_lossy()])?;
    Ok(())
}

pub(in crate::space) fn detach_copy(db: &Db) {
    let _ = db.execute_batch("DETACH DATABASE copie;");
}

/// Une transaction sans contrôle des clés étrangères.
pub(in crate::space) fn begin_unchecked(db: &Db) -> AppResult<()> {
    db.execute_batch("PRAGMA foreign_keys = OFF; BEGIN;")?;
    Ok(())
}

pub(in crate::space) fn commit(db: &Db) -> AppResult<()> {
    db.execute_batch("COMMIT;")?;
    Ok(())
}

pub(in crate::space) fn rollback(db: &Db) {
    let _ = db.execute_batch("ROLLBACK;");
}

pub(in crate::space) fn check_keys_again(db: &Db) {
    let _ = db.execute_batch("PRAGMA foreign_keys = ON;");
}

pub(in crate::space) fn keys_broken(db: &Db) -> AppResult<bool> {
    Ok(db.prepare("PRAGMA foreign_key_check")?.exists([])?)
}

pub(in crate::space) fn drop_table(db: &Db, table: &str) -> AppResult<()> {
    db.execute_batch(&format!("DROP TABLE IF EXISTS main.{};", quoted(table)))?;
    Ok(())
}

pub(in crate::space) fn empty_table(db: &Db, table: &str) -> AppResult<()> {
    db.execute_batch(&format!("DELETE FROM {};", quoted(table)))?;
    Ok(())
}

/// Type et SQL de ce que la copie attachée déclare pour ces tables, chaque table avant ses index et déclencheurs.
pub(in crate::space) fn copy_objects(db: &Db, tables: &[String]) -> AppResult<Vec<(String, String)>> {
    let mut statement = db.prepare(
        "SELECT type, sql FROM copie.sqlite_master WHERE sql IS NOT NULL AND tbl_name = ?1 ORDER BY CASE type WHEN 'table' THEN 0 ELSE 1 END, rowid",
    )?;
    let mut all = Vec::new();
    for table in tables {
        all.extend(statement.query_map([table], |row| Ok((row.get(0)?, row.get(1)?)))?.filter_map(Result::ok));
    }
    Ok(all)
}

/// Rejoue le SQL d’un objet de la copie.
pub(in crate::space) fn run(db: &Db, sql: &str) -> AppResult<()> {
    db.execute_batch(sql)?;
    Ok(())
}

pub(in crate::space) fn copy_rows(db: &Db, table: &str) -> AppResult<()> {
    db.execute_batch(&format!("INSERT INTO main.{0} SELECT * FROM copie.{0};", quoted(table)))?;
    Ok(())
}

/// Les migrations appliquées du module redeviennent celles de la copie attachée.
pub(in crate::space) fn restore_migrations(db: &Db, module: &str) -> AppResult<()> {
    db.execute("DELETE FROM main._alfred_migrations WHERE module = ?1", params![module])?;
    let has_migrations = db
        .prepare("SELECT 1 FROM copie.sqlite_master WHERE name = '_alfred_migrations'")?
        .exists([])?;
    if has_migrations {
        db.execute(
            "INSERT INTO main._alfred_migrations SELECT * FROM copie._alfred_migrations WHERE module = ?1",
            params![module],
        )?;
    }
    Ok(())
}

pub(in crate::space) fn applied_migrations(db: &Db, module: &str) -> AppResult<Vec<(String, Option<String>)>> {
    let mut statement = db.prepare("SELECT name, checksum FROM _alfred_migrations WHERE module = ?1 ORDER BY name")?;
    let rows = statement.query_map([module], |row| Ok((row.get(0)?, row.get(1)?)))?.filter_map(Result::ok).collect();
    Ok(rows)
}

/// Colonnes et lignes d’une table, en JSON.
pub(in crate::space) fn content(db: &Db, table: &str) -> AppResult<(Vec<String>, Vec<Value>)> {
    let mut statement = db.prepare(&format!("SELECT * FROM {}", quoted(table)))?;
    let columns: Vec<String> = statement.column_names().iter().map(|name| name.to_string()).collect();
    let mut rows = Vec::new();
    let mut cursor = statement.query([])?;
    while let Some(row) = cursor.next()? {
        rows.push(Value::Array((0..columns.len()).map(|index| crate::kernel::sql::to_json(row.get_ref(index).unwrap_or(ValueRef::Null))).collect()));
    }
    Ok((columns, rows))
}

/// Pourquoi des lignes d’un export ne s’ajoutent pas.
pub(in crate::space) enum RowsRefused {
    /// Une valeur `$blob` qui n’est pas du base64.
    Binary,
    /// Ce que SQLite en dit.
    Table(String),
}

fn json_to_value(value: &Value) -> Result<SqlValue, RowsRefused> {
    Ok(match value {
        Value::Null => SqlValue::Null,
        Value::Bool(flag) => SqlValue::Integer(i64::from(*flag)),
        Value::Number(number) => {
            number.as_i64().map(SqlValue::Integer).unwrap_or_else(|| SqlValue::Real(number.as_f64().unwrap_or_default()))
        }
        Value::String(text) => SqlValue::Text(text.clone()),
        Value::Object(object) if object.len() == 1 && object.contains_key("$blob") => {
            let encoded = object["$blob"].as_str().unwrap_or_default();
            SqlValue::Blob(
                base64::engine::general_purpose::STANDARD
                    .decode(encoded)
                    .map_err(|_| RowsRefused::Binary)?,
            )
        }
        other => SqlValue::Text(other.to_string()),
    })
}

/// Ajoute à `table` les lignes d’un export.
pub(in crate::space) fn insert_rows<'a>(db: &Db, table: &str, columns: &[String], rows: impl Iterator<Item = &'a Value>) -> Result<(), RowsRefused> {
    let sql = format!(
        "INSERT INTO {} ({}) VALUES ({})",
        quoted(table),
        columns.iter().map(|column| quoted(column)).collect::<Vec<_>>().join(", "),
        (1..=columns.len()).map(|index| format!("?{index}")).collect::<Vec<_>>().join(", ")
    );
    let mut statement = db.prepare(&sql).map_err(|error| RowsRefused::Table(error.to_string()))?;
    for row in rows {
        let values: Vec<SqlValue> =
            row.as_array().into_iter().flatten().map(json_to_value).collect::<Result<_, _>>()?;
        statement
            .execute(rusqlite::params_from_iter(values.iter()))
            .map_err(|error| RowsRefused::Table(error.to_string()))?;
    }
    Ok(())
}
