//! La base du partage d’équipe (`team_sync.rs`) : les lignes des tables partagées et leur état de référence
//! (`_alfred_sync_rows`).

use std::collections::{BTreeMap, BTreeSet};

use base64::Engine;
use rusqlite::types::Value as SqlValue;
use rusqlite::{params, Connection};
use serde_json::{Map, Value};

use crate::kernel::error::AppResult;
use crate::kernel::space::Space;

/// Les colonnes d’une table `(nom, rang dans la clé primaire)` ; aucune : la table n’existe pas.
pub(in crate::functions) fn columns(db: &Connection, table: &str) -> AppResult<Vec<(String, i64)>> {
    let mut statement = db.prepare("SELECT name, pk FROM pragma_table_info(?1)")?;
    let found =
        statement.query_map([table], |row| Ok((row.get(0)?, row.get(1)?)))?.filter_map(Result::ok).collect();
    Ok(found)
}

/// Le type déclaré d’une colonne ; vide s’il ne se lit pas.
pub(in crate::functions) fn column_type(db: &Connection, table: &str, column: &str) -> String {
    db.query_row("SELECT type FROM pragma_table_info(?1) WHERE name = ?2", params![table, column], |row| row.get(0))
        .unwrap_or_default()
}

pub(in crate::functions) fn forget_module(db: &Connection, module: &str) -> AppResult<()> {
    db.execute("DELETE FROM _alfred_sync_rows WHERE module = ?1", [module])?;
    Ok(())
}

pub(in crate::functions) fn to_sql(value: &Value) -> SqlValue {
    match value {
        Value::Null => SqlValue::Null,
        Value::Bool(flag) => SqlValue::Integer(i64::from(*flag)),
        Value::Number(number) => number
            .as_i64()
            .map(SqlValue::Integer)
            .unwrap_or_else(|| SqlValue::Real(number.as_f64().unwrap_or_default())),
        Value::String(text) => SqlValue::Text(text.clone()),
        Value::Object(object) => match object.get("$blob").and_then(Value::as_str) {
            Some(encoded) => {
                SqlValue::Blob(base64::engine::general_purpose::STANDARD.decode(encoded).unwrap_or_default())
            }
            None => SqlValue::Text(value.to_string()),
        },
        Value::Array(_) => SqlValue::Text(value.to_string()),
    }
}

pub(in crate::functions) fn ensure_state_table(db: &Connection) -> AppResult<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS _alfred_sync_rows (
           module TEXT NOT NULL, tbl TEXT NOT NULL, row_key TEXT NOT NULL, hash TEXT NOT NULL,
           PRIMARY KEY (module, tbl, row_key));",
    )?;
    Ok(())
}

pub(in crate::functions) fn local_rows(db: &Connection, table: &str, key: &str) -> AppResult<BTreeMap<String, Map<String, Value>>> {
    let mut statement = db.prepare(&format!("SELECT * FROM {}", crate::kernel::sql::quoted(table)))?;
    let names: Vec<String> = statement.column_names().iter().map(|name| name.to_string()).collect();
    let mut rows = statement.query([])?;
    let mut found = BTreeMap::new();
    while let Some(row) = rows.next()? {
        let mut object = Map::new();
        for (index, name) in names.iter().enumerate() {
            object.insert(name.clone(), crate::kernel::sql::to_json(row.get_ref(index)?));
        }
        let Some(id) = object.get(key).map(|value| match value {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        }) else {
            continue;
        };
        found.insert(id, object);
    }
    Ok(found)
}

pub(in crate::functions) fn base_rows(db: &Connection, module: &str, table: &str) -> AppResult<BTreeMap<String, String>> {
    let mut statement = db.prepare("SELECT row_key, hash FROM _alfred_sync_rows WHERE module = ?1 AND tbl = ?2")?;
    let rows = statement.query_map(params![module, table], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Écrit une ligne venue de l’équipe dans la base (ses seules colonnes connues ici), ou la supprime.
pub(in crate::functions) fn apply(db: &Connection, table: &str, key: &str, id: &str, row: Option<&Map<String, Value>>) -> AppResult<()> {
    match row {
        None => {
            db.execute(&format!("DELETE FROM {} WHERE {} = ?1", crate::kernel::sql::quoted(table), crate::kernel::sql::quoted(key)), [id])?;
        }
        Some(row) => {
            let mut statement = db.prepare("SELECT name FROM pragma_table_info(?1)")?;
            let known: BTreeSet<String> = statement.query_map([table], |row| row.get(0))?.filter_map(Result::ok).collect();
            let columns: Vec<&String> = row.keys().filter(|name| known.contains(*name)).collect();
            let values: Vec<SqlValue> = columns.iter().map(|name| to_sql(&row[*name])).collect();
            let names = columns.iter().map(|name| crate::kernel::sql::quoted(name)).collect::<Vec<_>>().join(", ");
            let marks = (1..=columns.len()).map(|index| format!("?{index}")).collect::<Vec<_>>().join(", ");
            db.execute(
                &format!("INSERT OR REPLACE INTO {} ({names}) VALUES ({marks})", crate::kernel::sql::quoted(table)),
                rusqlite::params_from_iter(values.iter()),
            )?;
        }
    }
    Ok(())
}

/// Note l’état partagé d’une ligne : son empreinte, ou son absence.
pub(in crate::functions) fn settle(db: &Connection, module: &str, table: &str, id: &str, hash: Option<&str>) -> AppResult<()> {
    match hash {
        Some(hash) => db.execute(
            "INSERT OR REPLACE INTO _alfred_sync_rows (module, tbl, row_key, hash) VALUES (?1, ?2, ?3, ?4)",
            params![module, table, id, hash],
        )?,
        None => db.execute(
            "DELETE FROM _alfred_sync_rows WHERE module = ?1 AND tbl = ?2 AND row_key = ?3",
            params![module, table, id],
        )?,
    };
    Ok(())
}

/// L’envoi est arrivé : ses lignes sont partagées. Noté avant, un envoi en échec ferait prendre ces lignes pour
/// supprimées par l’équipe au passage suivant, et les effacerait de la base locale.
pub(in crate::functions) fn settle_sent(space: &Space, module: &str, pending: &[(String, String, Option<String>)]) -> AppResult<()> {
    if pending.is_empty() {
        return Ok(());
    }
    let mut db = space.open_database()?;
    let transaction = db.transaction()?;
    for (table, id, hash) in pending {
        settle(&transaction, module, table, id, hash.as_deref())?;
    }
    transaction.commit()?;
    Ok(())
}
