//! La base de la recherche par le sens (`module_semantic.rs`) : les index notés, leurs vecteurs, les files des lignes
//! à calculer et les déclencheurs qui les remplissent.

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use crate::functions::adapters::file_text_store as text_store;
use crate::functions::module_semantic::RowId;
use crate::functions::semantic_models::FIRST_MODEL;
use crate::kernel::error::AppResult;
use crate::kernel::space::table_prefix;
use crate::space::api::IndexDecl;

pub(in crate::functions) fn ensure_tables(db: &Connection) -> AppResult<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS _alfred_semantic (
           module TEXT NOT NULL, id TEXT NOT NULL, definition TEXT NOT NULL, PRIMARY KEY (module, id));
         CREATE TABLE IF NOT EXISTS _alfred_vectors (
           module TEXT NOT NULL, idx TEXT NOT NULL, row_id INTEGER NOT NULL, vector BLOB NOT NULL,
           PRIMARY KEY (module, idx, row_id));
         CREATE TABLE IF NOT EXISTS _alfred_vector_queue (
           module TEXT NOT NULL, idx TEXT NOT NULL, row_id INTEGER NOT NULL, PRIMARY KEY (module, idx, row_id));
         CREATE TABLE IF NOT EXISTS _alfred_vector_model (id INTEGER PRIMARY KEY CHECK (id = 1), model TEXT NOT NULL);
         -- Les vecteurs, un par passage. `_alfred_vectors` garde ceux d’avant les passages, un par ligne, au modèle noté.
         CREATE TABLE IF NOT EXISTS _alfred_passages (
           model TEXT NOT NULL, module TEXT NOT NULL, idx TEXT NOT NULL, row_id INTEGER NOT NULL, part INTEGER NOT NULL,
           vector BLOB NOT NULL, PRIMARY KEY (model, module, idx, row_id, part));
         -- L’index qui se prépare : son modèle, si celui d’avant répond encore, et les lignes à calculer.
         CREATE TABLE IF NOT EXISTS _alfred_vector_next_model (
           id INTEGER PRIMARY KEY CHECK (id = 1), model TEXT NOT NULL, former INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS _alfred_vector_next (
           module TEXT NOT NULL, idx TEXT NOT NULL, row_id INTEGER NOT NULL, PRIMARY KEY (module, idx, row_id));",
    )?;
    Ok(())
}

/// `work` d’un seul tenant : tout, ou rien.
pub(in crate::functions) fn transaction<T>(db: &Connection, work: impl FnOnce() -> AppResult<T>) -> AppResult<T> {
    db.execute_batch("BEGIN IMMEDIATE;")?;
    match work() {
        Ok(value) => {
            db.execute_batch("COMMIT;")?;
            Ok(value)
        }
        Err(error) => {
            let _ = db.execute_batch("ROLLBACK;");
            Err(error)
        }
    }
}

/// Le modèle de l’index qui répond. Les vecteurs d’avant cette note sont ceux de multilingual-e5-small.
pub(in crate::functions) fn noted_model(db: &Connection) -> AppResult<Option<String>> {
    if let Some(noted) = db.query_row("SELECT model FROM _alfred_vector_model WHERE id = 1", [], |row| row.get(0)).optional()? {
        return Ok(Some(noted));
    }
    let any: bool = db.query_row("SELECT EXISTS (SELECT 1 FROM _alfred_vectors)", [], |row| row.get(0))?;
    Ok(any.then(|| FIRST_MODEL.to_string()))
}

/// L’index qui se prépare : son modèle, et si celui d’avant répond en attendant.
pub(in crate::functions) fn next_model(db: &Connection) -> AppResult<Option<(String, bool)>> {
    Ok(db.query_row("SELECT model, former FROM _alfred_vector_next_model WHERE id = 1", [], |row| Ok((row.get(0)?, row.get(1)?))).optional()?)
}

/// Toutes les lignes dans la file du nouvel index. Celles qui attendaient n’ont plus de vecteur juste : l’ancien index
/// les perd, pour savoir les refaire s’il revient ([`abandon`]).
pub(in crate::functions) fn prepare(db: &Connection, noted: &str) -> AppResult<()> {
    db.execute("DELETE FROM _alfred_passages WHERE model <> ?1", [noted])?;
    db.execute_batch(
        "DELETE FROM _alfred_vector_next;
         DELETE FROM _alfred_passages WHERE (module, idx, row_id) IN (SELECT module, idx, row_id FROM _alfred_vector_queue);
         DELETE FROM _alfred_vectors WHERE (module, idx, row_id) IN (SELECT module, idx, row_id FROM _alfred_vector_queue);
         DELETE FROM _alfred_vector_queue;",
    )?;
    enqueue_every_row(db, "_alfred_vector_next")
}

pub(in crate::functions) fn enqueue_every_row(db: &Connection, queue: &str) -> AppResult<()> {
    let mut statement = db.prepare("SELECT module, id, definition FROM _alfred_semantic")?;
    let indexes: Vec<(String, String, String)> =
        statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?.collect::<Result<_, _>>()?;
    for (module, id, definition) in indexes {
        let Ok(index) = serde_json::from_str::<IndexDecl>(&definition) else { continue };
        // Une table disparue (module en cours de migration) se remettra en file à la prochaine synchronisation.
        let _ = db.execute(&format!("INSERT OR IGNORE INTO {queue} SELECT ?1, ?2, rowid FROM {}", crate::kernel::sql::quoted(&index.table)), params![module, id]);
    }
    Ok(())
}

/// Le nouvel index est abandonné. Les lignes sans vecteur dans l’ancien se recalculent.
pub(in crate::functions) fn abandon(db: &Connection, noted: &str) -> AppResult<()> {
    db.execute("DELETE FROM _alfred_passages WHERE model <> ?1", [noted])?;
    db.execute_batch("DELETE FROM _alfred_vector_next; DELETE FROM _alfred_vector_next_model;")?;
    enqueue_every_row(db, "_alfred_vector_queue")?;
    db.execute_batch(
        "DELETE FROM _alfred_vector_queue WHERE (module, idx, row_id) IN (SELECT module, idx, row_id FROM _alfred_vectors)
           OR (module, idx, row_id) IN (SELECT module, idx, row_id FROM _alfred_passages);",
    )?;
    Ok(())
}

/// Le nouvel index est complet : il répond, l’ancien est effacé. Les lignes d’un module tenu à l’écart restent en file.
pub(in crate::functions) fn finish(db: &Connection, model: &str) -> AppResult<()> {
    transaction(db, || {
        db.execute("DELETE FROM _alfred_passages WHERE model <> ?1", [model])?;
        db.execute("INSERT OR REPLACE INTO _alfred_vector_model (id, model) VALUES (1, ?1)", [model])?;
        db.execute_batch(
            "DELETE FROM _alfred_vectors;
             INSERT OR IGNORE INTO _alfred_vector_queue SELECT module, idx, row_id FROM _alfred_vector_next;
             DELETE FROM _alfred_vector_next;
             DELETE FROM _alfred_vector_next_model;",
        )?;
        Ok(())
    })
}

/// Les tables qui portent les lignes d’un index.
pub(in crate::functions) const ROW_TABLES: [&str; 4] = ["_alfred_vectors", "_alfred_passages", "_alfred_vector_queue", "_alfred_vector_next"];

pub(in crate::functions) fn trigger_names(module: &str, index: &str) -> [String; 3] {
    let base = format!("_alfred_sem_{}{}", table_prefix(module), index.replace('-', "_"));
    ["ai", "au", "ad"].map(|suffix| format!("{base}_{suffix}"))
}

pub(in crate::functions) fn drop_index(db: &Connection, module: &str, id: &str) -> AppResult<()> {
    for name in trigger_names(module, id) {
        db.execute_batch(&format!("DROP TRIGGER IF EXISTS {};", crate::kernel::sql::quoted(&name)))?;
    }
    for table in ROW_TABLES {
        db.execute(&format!("DELETE FROM {table} WHERE module = ?1 AND idx = ?2"), params![module, id])?;
    }
    db.execute("DELETE FROM _alfred_semantic WHERE module = ?1 AND id = ?2", params![module, id])?;
    Ok(())
}

pub(in crate::functions) fn create_index(db: &Connection, module: &str, index: &IndexDecl) -> AppResult<()> {
    create_triggers(db, module, index)?;
    db.execute(
        &format!("INSERT OR IGNORE INTO _alfred_vector_queue SELECT ?1, ?2, rowid FROM {}", crate::kernel::sql::quoted(&index.table)),
        params![module, index.id],
    )?;
    text_store::enqueue_existing(db, module, index)
}

/// Les déclencheurs de l’index, à la place de ceux qui y sont.
pub(in crate::functions) fn create_triggers(db: &Connection, module: &str, index: &IndexDecl) -> AppResult<()> {
    for name in trigger_names(module, &index.id) {
        db.execute_batch(&format!("DROP TRIGGER IF EXISTS {};", crate::kernel::sql::quoted(&name)))?;
    }
    let [ai, au, ad] = trigger_names(module, &index.id).map(|name| crate::kernel::sql::quoted(&name));
    let target = crate::kernel::sql::quoted(&index.table);
    let (module_literal, id_literal) = (crate::kernel::sql::literal(module), crate::kernel::sql::literal(&index.id));
    let watched = index.columns.iter().chain(&index.files).map(|column| crate::kernel::sql::quoted(column)).collect::<Vec<_>>().join(", ");
    // Les fichiers cités partent en file : leur texte s’ajoute à la ligne quand il est lu (`file_text.rs`).
    text_store::ensure_table(db)?;
    let enqueue = text_store::enqueue_sql(module, &index.files);
    let forget: String = ROW_TABLES
        .iter()
        .map(|table| format!("DELETE FROM {table} WHERE module = {module_literal} AND idx = {id_literal} AND row_id = old.rowid;\n           "))
        .collect();
    db.execute_batch(&format!(
        "CREATE TRIGGER {ai} AFTER INSERT ON {target} BEGIN
           {enqueue}
           INSERT OR IGNORE INTO _alfred_vector_queue VALUES ({module_literal}, {id_literal}, new.rowid);
         END;
         CREATE TRIGGER {au} AFTER UPDATE OF {watched} ON {target} BEGIN
           {enqueue}
           INSERT OR IGNORE INTO _alfred_vector_queue VALUES ({module_literal}, {id_literal}, new.rowid);
         END;
         CREATE TRIGGER {ad} AFTER DELETE ON {target} BEGIN
           {forget}
         END;"
    ))?;
    Ok(())
}

/// Les déclencheurs d’un index dans la base.
#[derive(PartialEq)]
pub(in crate::functions) enum Triggers {
    Intact,
    /// Ceux d’une version d’Alfred d’avant les passages : rien n’est perdu, ils se remplacent.
    Older,
    /// Emportés avec leur table.
    Missing,
}

pub(in crate::functions) fn triggers(db: &Connection, module: &str, id: &str) -> AppResult<Triggers> {
    let (count, current): (i64, bool) = db.query_row(
        "SELECT count(*), COALESCE(max(instr(sql, '_alfred_vector_next') > 0), 0) FROM sqlite_master WHERE type = 'trigger' AND name IN (?1, ?2, ?3)",
        trigger_names(module, id),
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok(if count != 3 { Triggers::Missing } else if current { Triggers::Intact } else { Triggers::Older })
}

/// Un lot de lignes d’une file, sans celles des modules `excluded` (liste JSON).
pub(in crate::functions) fn waiting(db: &Connection, queue: &str, excluded: &str, limit: usize) -> AppResult<Vec<RowId>> {
    let mut statement =
        db.prepare(&format!("SELECT module, idx, row_id FROM {queue} WHERE module NOT IN (SELECT value FROM json_each(?2)) LIMIT ?1"))?;
    let rows = statement.query_map(params![limit as i64, excluded], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?.collect::<Result<_, _>>()?;
    Ok(rows)
}

pub(in crate::functions) fn to_blob(vector: &[f32]) -> Vec<u8> {
    vector.iter().flat_map(|value| value.to_le_bytes()).collect()
}

pub(in crate::functions) fn set_noted_model(db: &Connection, name: &str) -> rusqlite::Result<usize> {
    db.execute("INSERT OR REPLACE INTO _alfred_vector_model (id, model) VALUES (1, ?1)", [name])
}

pub(in crate::functions) fn set_next_model(db: &Connection, name: &str, former: bool) -> AppResult<()> {
    db.execute("INSERT OR REPLACE INTO _alfred_vector_next_model (id, model, former) VALUES (1, ?1, ?2)", params![name, former])?;
    Ok(())
}

/// Les index posés d’un module `(identifiant, déclaration)`.
pub(in crate::functions) fn applied(db: &Connection, module: &str) -> AppResult<Vec<(String, String)>> {
    let mut statement = db.prepare("SELECT id, definition FROM _alfred_semantic WHERE module = ?1")?;
    let found = statement.query_map([module], |row| Ok((row.get(0)?, row.get(1)?)))?.filter_map(Result::ok).collect();
    Ok(found)
}

pub(in crate::functions) fn index_ids(db: &Connection, module: &str) -> AppResult<Vec<String>> {
    let mut statement = db.prepare("SELECT id FROM _alfred_semantic WHERE module = ?1")?;
    let found = statement.query_map([module], |row| row.get(0))?.filter_map(Result::ok).collect();
    Ok(found)
}

pub(in crate::functions) fn save_definition(db: &Connection, module: &str, id: &str, definition: &str) -> AppResult<()> {
    db.execute(
        "INSERT OR REPLACE INTO _alfred_semantic (module, id, definition) VALUES (?1, ?2, ?3)",
        params![module, id, definition],
    )?;
    Ok(())
}

pub(in crate::functions) fn delete_rows(db: &Connection, table: &str, module: &str, index: &str) -> AppResult<()> {
    db.execute(&format!("DELETE FROM {table} WHERE module = ?1 AND idx = ?2"), params![module, index])?;
    Ok(())
}

pub(in crate::functions) fn column_names(db: &Connection, table: &str) -> AppResult<Vec<String>> {
    let mut statement = db.prepare("SELECT name FROM pragma_table_info(?1)")?;
    let found = statement.query_map([table], |row| row.get(0))?.filter_map(Result::ok).collect();
    Ok(found)
}

pub(in crate::functions) fn move_to_next(db: &Connection, module: &str, index: &str, row_id: i64) -> AppResult<()> {
    db.execute("INSERT OR IGNORE INTO _alfred_vector_next VALUES (?1, ?2, ?3)", params![module, index, row_id])?;
    db.execute("DELETE FROM _alfred_vector_queue WHERE module = ?1 AND idx = ?2 AND row_id = ?3", params![module, index, row_id])?;
    Ok(())
}

/// Le texte d’une ligne, d’après les expressions de ses colonnes.
pub(in crate::functions) fn row_text(db: &Connection, columns: &str, table: &str, row_id: i64) -> Option<String> {
    db.query_row(&format!("SELECT {columns} FROM {} AS t WHERE t.rowid = ?1", crate::kernel::sql::quoted(table)), [row_id], |row| row.get(0)).ok()
}

pub(in crate::functions) fn delete_passages(db: &Connection, model: &str, module: &str, index: &str, row_id: i64) -> AppResult<()> {
    db.execute("DELETE FROM _alfred_passages WHERE model = ?1 AND module = ?2 AND idx = ?3 AND row_id = ?4", params![model, module, index, row_id])?;
    Ok(())
}

pub(in crate::functions) fn delete_former_vector(db: &Connection, module: &str, index: &str, row_id: i64) -> AppResult<()> {
    db.execute("DELETE FROM _alfred_vectors WHERE module = ?1 AND idx = ?2 AND row_id = ?3", params![module, index, row_id])?;
    Ok(())
}

pub(in crate::functions) fn add_passage(db: &Connection, model: &str, (module, index, row_id): (&str, &str, i64), part: usize, vector: &[f32]) -> AppResult<()> {
    db.execute(
        "INSERT INTO _alfred_passages (model, module, idx, row_id, part, vector) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![model, module, index, row_id, part as i64, to_blob(vector)],
    )?;
    Ok(())
}

pub(in crate::functions) fn unqueue(db: &Connection, queue: &str, module: &str, index: &str, row_id: i64) -> AppResult<()> {
    db.execute(&format!("DELETE FROM {queue} WHERE module = ?1 AND idx = ?2 AND row_id = ?3"), params![module, index, row_id])?;
    Ok(())
}

pub(in crate::functions) fn count_indexed(db: &Connection, module: &str, index: &str, model: &str, former_vectors: bool) -> AppResult<i64> {
    Ok(db.query_row(
        "SELECT count(*) FROM (SELECT row_id FROM _alfred_passages WHERE model = ?3 AND module = ?1 AND idx = ?2
           UNION SELECT row_id FROM _alfred_vectors WHERE ?4 AND module = ?1 AND idx = ?2)",
        params![module, index, model, former_vectors],
        |row| row.get(0),
    )?)
}

pub(in crate::functions) fn count_pending(db: &Connection, module: &str, index: &str, building: bool) -> AppResult<i64> {
    Ok(db.query_row(
        "SELECT count(*) FROM (SELECT row_id FROM _alfred_vector_queue WHERE module = ?1 AND idx = ?2
           UNION SELECT row_id FROM _alfred_vector_next WHERE ?3 AND module = ?1 AND idx = ?2)",
        params![module, index, building],
        |row| row.get(0),
    )?)
}

/// Donne à `each` les vecteurs d’un index, lus dans la base sans copie.
pub(in crate::functions) fn each_vector(db: &Connection, module: &str, index: &str, model: &str, former_vectors: bool, mut each: impl FnMut(i64, &[u8])) -> AppResult<()> {
    let mut statement = db.prepare(
        "SELECT row_id, vector FROM _alfred_passages WHERE model = ?3 AND module = ?1 AND idx = ?2
         UNION ALL SELECT row_id, vector FROM _alfred_vectors WHERE ?4 AND module = ?1 AND idx = ?2",
    )?;
    let mut rows = statement.query(params![module, index, model, former_vectors])?;
    while let Some(row) = rows.next()? {
        each(row.get(0)?, row.get_ref(1)?.as_blob().unwrap_or_default());
    }
    Ok(())
}

/// La clé d’une ligne trouvée, par `key_sql` (`SELECT <clé> FROM <table> WHERE rowid = ?1`).
pub(in crate::functions) fn row_key(db: &Connection, key_sql: &str, row_id: i64) -> rusqlite::Result<Value> {
    db.query_row(key_sql, [row_id], |row| {
        Ok(match row.get_ref(0)? {
            rusqlite::types::ValueRef::Integer(number) => json!(number),
            rusqlite::types::ValueRef::Real(number) => json!(number),
            rusqlite::types::ValueRef::Text(text) => json!(String::from_utf8_lossy(text)),
            _ => Value::Null,
        })
    })
}
