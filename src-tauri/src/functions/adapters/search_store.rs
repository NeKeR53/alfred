//! Les index plein texte d’un module (`module_search.rs`) : registre, tables FTS5 et leurs déclencheurs.

use rusqlite::{params, Connection};
use serde_json::{json, Value};

use crate::kernel::error::{AppError, AppResult};
use crate::kernel::sql::quoted;
use crate::space::api::IndexDecl;

/// Repères d’un passage trouvé dans l’extrait, retirés avant de rendre le texte.
pub(in crate::functions) const MARK_START: char = '\u{e000}';
pub(in crate::functions) const MARK_END: char = '\u{e001}';

pub(in crate::functions) fn ensure_registry(db: &Connection) -> AppResult<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS _alfred_search (
           module TEXT NOT NULL, id TEXT NOT NULL, definition TEXT NOT NULL, PRIMARY KEY (module, id));",
    )?;
    Ok(())
}

pub(in crate::functions) fn columns_of(db: &Connection, table: &str) -> AppResult<Vec<String>> {
    let mut statement = db.prepare("SELECT name FROM pragma_table_info(?1)")?;
    let columns = statement.query_map([table], |row| row.get(0))?.filter_map(Result::ok).collect();
    Ok(columns)
}

/// L’instruction qui a créé la table ; `None` si elle ne se lit pas.
pub(in crate::functions) fn table_sql(db: &Connection, table: &str) -> Option<String> {
    db.query_row("SELECT sql FROM sqlite_master WHERE name = ?1", [table], |row| row.get::<_, Option<String>>(0)).ok().flatten()
}

/// Les index posés et leur définition.
pub(in crate::functions) fn applied(db: &Connection, module: &str) -> AppResult<Vec<(String, String)>> {
    let mut statement = db.prepare("SELECT id, definition FROM _alfred_search WHERE module = ?1")?;
    let found = statement.query_map([module], |row| Ok((row.get(0)?, row.get(1)?)))?.filter_map(Result::ok).collect();
    Ok(found)
}

pub(in crate::functions) fn ids(db: &Connection, module: &str) -> AppResult<Vec<String>> {
    let mut statement = db.prepare("SELECT id FROM _alfred_search WHERE module = ?1")?;
    let found = statement.query_map([module], |row| row.get(0))?.filter_map(Result::ok).collect();
    Ok(found)
}

pub(in crate::functions) fn drop_index(db: &Connection, module: &str, id: &str, table: &str) -> AppResult<()> {
    for suffix in ["ai", "ad", "au"] {
        db.execute_batch(&format!("DROP TRIGGER IF EXISTS {};", quoted(&format!("{table}_{suffix}"))))?;
    }
    db.execute_batch(&format!("DROP TABLE IF EXISTS {};", quoted(table)))?;
    db.execute("DELETE FROM _alfred_search WHERE module = ?1 AND id = ?2", params![module, id])?;
    Ok(())
}

/// Crée la table FTS5 `table`, à contenu externe, et ses déclencheurs, puis l’alimente avec les lignes existantes.
pub(in crate::functions) fn create_index(db: &Connection, table: &str, index: &IndexDecl) -> AppResult<()> {
    let content = quoted(&index.table);
    let columns: Vec<String> = index.columns.iter().map(|column| quoted(column)).collect();
    let list = columns.join(", ");
    let new_values = index.columns.iter().map(|column| format!("new.{}", quoted(column))).collect::<Vec<_>>().join(", ");
    let old_values = index.columns.iter().map(|column| format!("old.{}", quoted(column))).collect::<Vec<_>>().join(", ");
    let fts = quoted(table);
    db.execute_batch(&format!(
        "CREATE VIRTUAL TABLE {fts} USING fts5({list}, content={content}, content_rowid='rowid', tokenize='unicode61 remove_diacritics 2');
         CREATE TRIGGER {ai} AFTER INSERT ON {content} BEGIN
           INSERT INTO {fts} (rowid, {list}) VALUES (new.rowid, {new_values});
         END;
         CREATE TRIGGER {ad} AFTER DELETE ON {content} BEGIN
           INSERT INTO {fts} ({fts}, rowid, {list}) VALUES ('delete', old.rowid, {old_values});
         END;
         CREATE TRIGGER {au} AFTER UPDATE ON {content} BEGIN
           INSERT INTO {fts} ({fts}, rowid, {list}) VALUES ('delete', old.rowid, {old_values});
           INSERT INTO {fts} (rowid, {list}) VALUES (new.rowid, {new_values});
         END;
         INSERT INTO {fts} ({fts}) VALUES ('rebuild');",
        ai = quoted(&format!("{table}_ai")),
        ad = quoted(&format!("{table}_ad")),
        au = quoted(&format!("{table}_au")),
    ))?;
    Ok(())
}

/// Les colonnes d’un index à contenu propre : celles de la table, puis `files_column`.
fn with_files(index: &IndexDecl, files_column: &str) -> String {
    index.columns.iter().map(|column| quoted(column)).chain(std::iter::once(quoted(files_column))).collect::<Vec<_>>().join(", ")
}

/// Les valeurs d’une ligne désignée par `row` (`new.`, `t.`) ; `files_of` dit le texte de ses fichiers.
fn row_values(index: &IndexDecl, row: &str, files_of: &dyn Fn(&str) -> String) -> String {
    index.columns.iter().map(|column| format!("{row}{}", quoted(column))).chain(std::iter::once(files_of(row))).collect::<Vec<_>>().join(", ")
}

/// La table FTS5 `table` d’un index qui cite des fichiers, et ses déclencheurs ; `enqueue` met les fichiers cités en file.
pub(in crate::functions) fn create_index_with_files(
    db: &Connection,
    table: &str,
    index: &IndexDecl,
    files_column: &str,
    enqueue: &str,
    files_of: &dyn Fn(&str) -> String,
) -> AppResult<()> {
    let fts = quoted(table);
    let content = quoted(&index.table);
    let list = with_files(index, files_column);
    db.execute_batch(&format!(
        "CREATE VIRTUAL TABLE {fts} USING fts5({list}, tokenize='unicode61 remove_diacritics 2');
         CREATE TRIGGER {ai} AFTER INSERT ON {content} BEGIN
           {enqueue}
           INSERT INTO {fts} (rowid, {list}) VALUES (new.rowid, {new_values});
         END;
         CREATE TRIGGER {ad} AFTER DELETE ON {content} BEGIN
           DELETE FROM {fts} WHERE rowid = old.rowid;
         END;
         CREATE TRIGGER {au} AFTER UPDATE ON {content} BEGIN
           {enqueue}
           DELETE FROM {fts} WHERE rowid = old.rowid;
           INSERT INTO {fts} (rowid, {list}) VALUES (new.rowid, {new_values});
         END;
         INSERT INTO {fts} (rowid, {list}) SELECT t.rowid, {t_values} FROM {content} AS t;",
        ai = quoted(&format!("{table}_ai")),
        ad = quoted(&format!("{table}_ad")),
        au = quoted(&format!("{table}_au")),
        new_values = row_values(index, "new.", files_of),
        t_values = row_values(index, "t.", files_of),
    ))?;
    Ok(())
}

/// Récrit dans `table` les lignes choisies par `filter` (`WHERE …` sur `t`, paramètre `?1`), d’un bloc.
pub(in crate::functions) fn refresh_rows(
    db: &Connection,
    table: &str,
    index: &IndexDecl,
    files_column: &str,
    files_of: &dyn Fn(&str) -> String,
    filter: &str,
    param: &str,
) -> AppResult<()> {
    let fts = quoted(table);
    let content = quoted(&index.table);
    let list = with_files(index, files_column);
    let values = row_values(index, "t.", files_of);
    db.execute_batch("SAVEPOINT refresh_rows;")?;
    let result = (|| -> AppResult<()> {
        db.execute(&format!("DELETE FROM {fts} WHERE rowid IN (SELECT t.rowid FROM {content} AS t {filter})"), [param])?;
        db.execute(&format!("INSERT INTO {fts} (rowid, {list}) SELECT t.rowid, {values} FROM {content} AS t {filter}"), [param])?;
        Ok(())
    })();
    match result {
        Ok(()) => db.execute_batch("RELEASE refresh_rows;")?,
        Err(error) => {
            let _ = db.execute_batch("ROLLBACK TO refresh_rows; RELEASE refresh_rows;");
            return Err(error);
        }
    }
    Ok(())
}

/// La table et ses trois déclencheurs sont là.
pub(in crate::functions) fn intact(db: &Connection, table: &str) -> AppResult<bool> {
    let count: i64 = db.query_row(
        "SELECT count(*) FROM sqlite_master WHERE name IN (?1, ?2, ?3, ?4)",
        params![table, format!("{table}_ai"), format!("{table}_ad"), format!("{table}_au")],
        |row| row.get(0),
    )?;
    Ok(count == 4)
}

/// Pose un index en une transaction, avec sa définition : `create` le construit après le retrait de l’ancien. Le
/// résultat intérieur dit ce que la base a refusé, tout étant alors annulé.
pub(in crate::functions) fn replace(
    db: &Connection,
    module: &str,
    id: &str,
    definition: &str,
    create: impl FnOnce() -> AppResult<()>,
) -> AppResult<AppResult<()>> {
    db.execute_batch("BEGIN;")?;
    let result = create().and_then(|()| {
        db.execute("INSERT INTO _alfred_search (module, id, definition) VALUES (?1, ?2, ?3)", params![module, id, definition])?;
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

/// Ce que la base a répondu à une expression refusée, et l’erreur telle qu’elle remonte.
pub(in crate::functions) struct Refused {
    pub text: String,
    pub error: AppError,
}

impl From<rusqlite::Error> for Refused {
    fn from(error: rusqlite::Error) -> Self {
        Self { text: error.to_string(), error: error.into() }
    }
}

pub(in crate::functions) fn count(db: &Connection, table: &str, expression: &str) -> Result<i64, Refused> {
    let fts = quoted(table);
    Ok(db.query_row(&format!("SELECT count(*) FROM {fts} WHERE {fts} MATCH ?1"), [expression], |row| row.get(0))?)
}

/// Les lignes trouvées, la meilleure d’abord : clé, rang bm25, extrait marqué.
pub(in crate::functions) fn matches(
    db: &Connection,
    table: &str,
    index: &IndexDecl,
    expression: &str,
    limit: usize,
    offset: usize,
) -> Result<Vec<(Value, f64, String)>, Refused> {
    let fts = quoted(table);
    let sql = format!(
        "SELECT t.{key}, bm25({fts}), snippet({fts}, -1, ?2, ?3, '…', 16)
         FROM {fts} JOIN {table} AS t ON t.rowid = {fts}.rowid
         WHERE {fts} MATCH ?1 ORDER BY bm25({fts}) LIMIT ?4 OFFSET ?5",
        key = quoted(index.key()),
        table = quoted(&index.table),
    );
    let mut statement = db.prepare(&sql)?;
    let rows = statement.query_map(
        params![expression, MARK_START.to_string(), MARK_END.to_string(), limit as i64, offset as i64],
        |row| {
            let key = match row.get_ref(0)? {
                rusqlite::types::ValueRef::Integer(number) => json!(number),
                rusqlite::types::ValueRef::Real(number) => json!(number),
                rusqlite::types::ValueRef::Text(text) => json!(String::from_utf8_lossy(text)),
                _ => Value::Null,
            };
            let rank: f64 = row.get(1)?;
            let snippet: Option<String> = row.get(2)?;
            Ok((key, rank, snippet.unwrap_or_default()))
        },
    )?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
