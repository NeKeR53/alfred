//! L’historique des données d’un module (`module_history.rs`) : la table, les déclencheurs et les requêtes de remise.

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use crate::kernel::error::{AppError, AppResult};
use crate::kernel::sql::{literal, quoted};

pub(in crate::functions) fn ensure_tables(db: &Connection) -> AppResult<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS _alfred_history (
           id INTEGER PRIMARY KEY AUTOINCREMENT, module TEXT NOT NULL, tbl TEXT NOT NULL, row_key TEXT,
           op TEXT NOT NULL, before TEXT, after TEXT, actor TEXT NOT NULL, at TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS _alfred_history_row ON _alfred_history (module, tbl, row_key, id);
         CREATE TABLE IF NOT EXISTS _alfred_history_tables (
           module TEXT NOT NULL, tbl TEXT NOT NULL, definition TEXT NOT NULL, PRIMARY KEY (module, tbl));",
    )?;
    Ok(())
}

/// Les colonnes d’une table `(nom, rang dans la clé primaire)`, dans leur ordre.
pub(in crate::functions) fn columns(db: &Connection, table: &str) -> AppResult<Vec<(String, i64)>> {
    let mut statement = db.prepare("SELECT name, pk FROM pragma_table_info(?1) ORDER BY cid")?;
    let found = statement.query_map([table], |row| Ok((row.get(0)?, row.get(1)?)))?.filter_map(Result::ok).collect();
    Ok(found)
}

/// Les tables dont les déclencheurs sont posés, et la structure qu’ils suivent.
pub(in crate::functions) fn applied(db: &Connection, module: &str) -> AppResult<Vec<(String, String)>> {
    let mut statement = db.prepare("SELECT tbl, definition FROM _alfred_history_tables WHERE module = ?1")?;
    let found = statement.query_map([module], |row| Ok((row.get(0)?, row.get(1)?)))?.filter_map(Result::ok).collect();
    Ok(found)
}

fn trigger_names(table: &str) -> [String; 3] {
    ["ai", "au", "ad"].map(|suffix| format!("_alfred_hist_{table}_{suffix}"))
}

/// `json_object(...)` d’une ligne (`new` ou `old`) ; un BLOB devient `{ "$blob": "<hex>" }`.
fn row_json(prefix: &str, columns: &[String]) -> String {
    let fields: Vec<String> = columns
        .iter()
        .map(|column| {
            let value = format!("{prefix}.{}", quoted(column));
            format!("{}, CASE WHEN typeof({value}) = 'blob' THEN json_object('$blob', hex({value})) ELSE {value} END", literal(column))
        })
        .collect();
    format!("json_object({})", fields.join(", "))
}

pub(in crate::functions) fn drop_table(db: &Connection, module: &str, table: &str) -> AppResult<()> {
    for name in trigger_names(table) {
        db.execute_batch(&format!("DROP TRIGGER IF EXISTS {};", quoted(&name)))?;
    }
    db.execute("DELETE FROM _alfred_history_tables WHERE module = ?1 AND tbl = ?2", params![module, table])?;
    Ok(())
}

fn create_triggers(db: &Connection, module: &str, table: &str, columns: &[String], key: &str) -> AppResult<()> {
    let [ai, au, ad] = trigger_names(table).map(|name| quoted(&name));
    let target = quoted(table);
    let (module, table_literal) = (literal(module), literal(table));
    let key_of = |prefix: &str| if key == "rowid" { format!("{prefix}.rowid") } else { format!("{prefix}.{}", quoted(key)) };
    let insert = |op: &str, row_key: String, before: &str, after: &str| {
        format!(
            "INSERT INTO _alfred_history (module, tbl, row_key, op, before, after, actor, at)
             VALUES ({module}, {table_literal}, CAST({row_key} AS TEXT), '{op}', {before}, {after}, alfred_actor(), strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));"
        )
    };
    let (new_row, old_row) = (row_json("new", columns), row_json("old", columns));
    db.execute_batch(&format!(
        "CREATE TRIGGER {ai} AFTER INSERT ON {target} BEGIN {} END;
         CREATE TRIGGER {au} AFTER UPDATE ON {target} BEGIN {} END;
         CREATE TRIGGER {ad} AFTER DELETE ON {target} BEGIN {} END;",
        insert("insert", key_of("new"), "NULL", &new_row),
        insert("update", key_of("new"), &old_row, &new_row),
        insert("delete", key_of("old"), &old_row, "NULL"),
    ))?;
    Ok(())
}

pub(in crate::functions) fn intact(db: &Connection, table: &str) -> AppResult<bool> {
    let [ai, au, ad] = trigger_names(table);
    let count: i64 =
        db.query_row("SELECT count(*) FROM sqlite_master WHERE type = 'trigger' AND name IN (?1, ?2, ?3)", params![ai, au, ad], |row| row.get(0))?;
    Ok(count == 3)
}

/// Repose les déclencheurs d’une table en une transaction. Le résultat intérieur dit ce que la base a refusé, tout
/// étant alors annulé ; l’extérieur, que la transaction elle-même a échoué.
pub(in crate::functions) fn install(db: &Connection, module: &str, table: &str, columns: &[String], key: &str, definition: &str) -> AppResult<AppResult<()>> {
    db.execute_batch("BEGIN;")?;
    let result = drop_table(db, module, table)
        .and_then(|()| create_triggers(db, module, table, columns, key))
        .and_then(|()| {
            db.execute("INSERT INTO _alfred_history_tables (module, tbl, definition) VALUES (?1, ?2, ?3)", params![module, table, definition])?;
            Ok::<(), AppError>(())
        });
    match result {
        Ok(()) => db.execute_batch("COMMIT;")?,
        Err(error) => {
            let _ = db.execute_batch("ROLLBACK;");
            return Ok(Err(error));
        }
    }
    Ok(Ok(()))
}

pub(in crate::functions) fn tables(db: &Connection, module: &str) -> AppResult<Vec<String>> {
    let mut statement = db.prepare("SELECT tbl FROM _alfred_history_tables WHERE module = ?1")?;
    let found = statement.query_map([module], |row| row.get(0))?.filter_map(Result::ok).collect();
    Ok(found)
}

pub(in crate::functions) fn delete_changes(db: &Connection, module: &str) -> AppResult<()> {
    db.execute("DELETE FROM _alfred_history WHERE module = ?1", [module])?;
    Ok(())
}

/// Retire les changements de plus de `days` jours, puis ceux au-delà des `rows` derniers de chaque table.
pub(in crate::functions) fn prune(db: &Connection, module: &str, days: i64, rows: i64) -> AppResult<()> {
    db.execute(
        &format!("DELETE FROM _alfred_history WHERE module = ?1 AND at < strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-{days} days')"),
        [module],
    )?;
    db.execute(
        "DELETE FROM _alfred_history WHERE module = ?1 AND id IN (
           SELECT id FROM (SELECT id, row_number() OVER (PARTITION BY tbl ORDER BY id DESC) AS rang
                           FROM _alfred_history WHERE module = ?1) WHERE rang > ?2)",
        params![module, rows],
    )?;
    Ok(())
}

fn change(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let parse = |text: Option<String>| text.and_then(|text| serde_json::from_str::<Value>(&text).ok()).unwrap_or(Value::Null);
    Ok(json!({
        "id": row.get::<_, i64>(0)?,
        "table": row.get::<_, String>(1)?,
        "key": row.get::<_, Option<String>>(2)?,
        "op": row.get::<_, String>(3)?,
        "before": parse(row.get(4)?),
        "after": parse(row.get(5)?),
        "actor": row.get::<_, String>(6)?,
        "at": row.get::<_, String>(7)?,
    }))
}

/// Les changements du module, les plus récents d’abord ; `table` et `key` les restreignent.
pub(in crate::functions) fn changes(db: &Connection, module: &str, table: Option<&str>, key: Option<&str>, limit: usize) -> AppResult<Vec<Value>> {
    let mut statement = db.prepare(
        "SELECT id, tbl, row_key, op, before, after, actor, at FROM _alfred_history
         WHERE module = ?1 AND (?2 IS NULL OR tbl = ?2) AND (?3 IS NULL OR row_key = ?3)
         ORDER BY id DESC LIMIT ?4",
    )?;
    let found = statement.query_map(params![module, table, key, limit as i64], change)?.filter_map(Result::ok).collect();
    Ok(found)
}

pub(in crate::functions) fn find_change(db: &Connection, module: &str, id: i64) -> AppResult<Option<Value>> {
    Ok(db
        .query_row(
            "SELECT id, tbl, row_key, op, before, after, actor, at FROM _alfred_history WHERE id = ?1 AND module = ?2",
            params![id, module],
            change,
        )
        .optional()?)
}

/// La condition qui désigne une ligne par sa clé, en premier paramètre.
fn where_key(key: &str) -> String {
    if key == "rowid" { "rowid = ?1".to_string() } else { format!("{} = ?1", quoted(key)) }
}

/// Les instructions que la remise fait passer par la base de l’espace, au nom du module.
pub(in crate::functions) fn delete_statement(table: &str, key: &str) -> String {
    format!("DELETE FROM {} WHERE {}", quoted(table), where_key(key))
}

pub(in crate::functions) fn count_statement(table: &str, key: &str) -> String {
    format!("SELECT count(*) AS n FROM {} WHERE {}", quoted(table), where_key(key))
}

/// La clé en premier paramètre, puis une valeur par colonne de `names`.
pub(in crate::functions) fn update_statement(table: &str, key: &str, names: &[String]) -> String {
    let set: Vec<String> = names.iter().enumerate().map(|(index, name)| format!("{} = ?{}", quoted(name), index + 2)).collect();
    format!("UPDATE {} SET {} WHERE {}", quoted(table), set.join(", "), where_key(key))
}

pub(in crate::functions) fn insert_statement(table: &str, names: &[String]) -> String {
    let placeholders: Vec<String> = (1..=names.len()).map(|index| format!("?{index}")).collect();
    format!("INSERT INTO {} ({}) VALUES ({})", quoted(table), names.iter().map(|name| quoted(name)).collect::<Vec<_>>().join(", "), placeholders.join(", "))
}
