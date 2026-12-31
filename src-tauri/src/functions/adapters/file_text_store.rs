//! La base du texte des fichiers (`file_text.rs`) : la file `_alfred_file_text`, et le SQL que les index en tirent.

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use crate::kernel::error::AppResult;
use crate::kernel::space::Space;
use crate::space::api::IndexDecl;

pub fn ensure_table(db: &Connection) -> AppResult<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS _alfred_file_text (
           module TEXT NOT NULL, file_id TEXT NOT NULL,
           status TEXT NOT NULL DEFAULT 'pending', -- pending, done, ocr (attend le modèle d’OCR), failed
           sha256 TEXT, text TEXT, error TEXT, PRIMARY KEY (module, file_id));
         CREATE INDEX IF NOT EXISTS _alfred_file_text_status ON _alfred_file_text (status);",
    )?;
    Ok(())
}

/// Identifiants de fichiers d’une valeur de colonne : un identifiant seul, ou une liste JSON d’identifiants.
fn ids_sql(value: &str) -> String {
    format!(
        "(SELECT value FROM json_each(CASE WHEN json_valid({value}) AND json_type({value}) = 'array' THEN {value} ELSE json_array({value}) END) \
         WHERE value IS NOT NULL AND value <> '')"
    )
}

/// Texte des fichiers que citent les colonnes `files` d’une ligne (`row` : `new.`, `old.` ou `t.`), vide s’il n’est
/// pas encore lu.
pub fn text_sql(module: &str, files: &[String], row: &str) -> String {
    let parts: Vec<String> = files
        .iter()
        .map(|column| {
            format!(
                "COALESCE((SELECT group_concat(ft.text, char(10)) FROM _alfred_file_text AS ft \
                 WHERE ft.module = {} AND ft.text IS NOT NULL AND ft.file_id IN {}), '')",
                crate::kernel::sql::literal(module),
                ids_sql(&format!("{row}{}", crate::kernel::sql::quoted(column)))
            )
        })
        .collect();
    parts.join(" || char(10) || ")
}

/// Instructions de déclencheur qui mettent en file les fichiers cités par la ligne `new`.
pub fn enqueue_sql(module: &str, files: &[String]) -> String {
    files
        .iter()
        .map(|column| {
            format!(
                "INSERT OR IGNORE INTO _alfred_file_text (module, file_id) SELECT {}, value FROM {};",
                crate::kernel::sql::literal(module),
                ids_sql(&format!("new.{}", crate::kernel::sql::quoted(column)))
            )
        })
        .collect()
}

/// Condition « la ligne `t` cite le fichier `?1` ».
fn cites_sql(files: &[String]) -> String {
    files.iter().map(|column| format!("?1 IN {}", ids_sql(&format!("t.{}", crate::kernel::sql::quoted(column))))).collect::<Vec<_>>().join(" OR ")
}

/// Met en file les fichiers déjà cités par les lignes de la table d’un index.
pub fn enqueue_existing(db: &Connection, module: &str, index: &IndexDecl) -> AppResult<()> {
    for column in &index.files {
        let value = format!("t.{}", crate::kernel::sql::quoted(column));
        db.execute(
            &format!(
                "INSERT OR IGNORE INTO _alfred_file_text (module, file_id) SELECT ?1, j.value FROM {} AS t,                  json_each(CASE WHEN json_valid({value}) AND json_type({value}) = 'array' THEN {value} ELSE json_array({value}) END) AS j                  WHERE j.value IS NOT NULL AND j.value <> ''",
                crate::kernel::sql::quoted(&index.table),
            ),
            [module],
        )?;
    }
    Ok(())
}

pub fn drop_module(db: &Connection, module: &str) -> AppResult<()> {
    ensure_table(db)?;
    db.execute("DELETE FROM _alfred_file_text WHERE module = ?1", [module])?;
    Ok(())
}

/// Remet à jour les lignes des index du module qui citent `file` : le sens est recalculé, la recherche plein texte
/// reçoit le nouveau texte.
pub(in crate::functions) fn refresh_citing(db: &Connection, space: &Space, module: &str, file: &str) {
    let Ok(manifest) = space.module(module) else { return };
    for index in manifest.semantic.iter().filter(|index| !index.files.is_empty()) {
        let _ = db.execute(
            &format!(
                "INSERT OR IGNORE INTO _alfred_vector_queue (module, idx, row_id) SELECT ?2, ?3, t.rowid FROM {} AS t WHERE {}",
                crate::kernel::sql::quoted(&index.table),
                cites_sql(&index.files)
            ),
            params![file, module, index.id],
        );
    }
    for index in manifest.search.iter().filter(|index| !index.files.is_empty()) {
        let _ = crate::functions::module_search::refresh_rows(db, module, index, &format!("WHERE {}", cites_sql(&index.files)), file);
    }
}

/// Un fichier retiré du module : son texte quitte les index.
pub fn forget(space: &Space, module: &str, file: &str) -> AppResult<()> {
    let db = space.open_database()?;
    ensure_table(&db)?;
    if db.execute("DELETE FROM _alfred_file_text WHERE module = ?1 AND file_id = ?2", params![module, file])? > 0 {
        refresh_citing(&db, space, module, file);
    }
    Ok(())
}

/// Ce qu’il reste à lire des fichiers d’un module.
pub fn counts(space: &Space, module: &str) -> AppResult<Value> {
    let db = space.open_database()?;
    ensure_table(&db)?;
    let count = |status: &str| -> AppResult<i64> {
        Ok(db.query_row("SELECT count(*) FROM _alfred_file_text WHERE module = ?1 AND status = ?2", params![module, status], |row| row.get(0))?)
    };
    Ok(json!({ "pending": count("pending")?, "waitingOcr": count("ocr")?, "failed": count("failed")? }))
}

/// Les fichiers qui attendaient l’OCR repassent en file.
pub(in crate::functions) fn retry_waiting(db: &Connection) -> AppResult<()> {
    db.execute("UPDATE _alfred_file_text SET status = 'pending' WHERE status = 'ocr'", [])?;
    Ok(())
}

/// Les fichiers en file `(module, fichier)`.
pub(in crate::functions) fn pending(db: &Connection, limit: usize) -> AppResult<Vec<(String, String)>> {
    let mut statement = db.prepare("SELECT module, file_id FROM _alfred_file_text WHERE status = 'pending' LIMIT ?1")?;
    let found = statement.query_map([limit as i64], |row| Ok((row.get(0)?, row.get(1)?)))?.filter_map(Result::ok).collect();
    Ok(found)
}

/// Le texte déjà lu d’un même contenu, dans ce module.
pub(in crate::functions) fn known_text(db: &Connection, module: &str, sha256: &str) -> AppResult<Option<String>> {
    Ok(db
        .query_row(
            "SELECT text FROM _alfred_file_text WHERE module = ?1 AND sha256 = ?2 AND status = 'done' AND text IS NOT NULL LIMIT 1",
            params![module, sha256],
            |row| row.get(0),
        )
        .optional()?)
}

pub(in crate::functions) fn keep(db: &Connection, module: &str, file: &str, status: &str, sha256: Option<&str>, text: Option<&str>, error: Option<&str>) -> AppResult<()> {
    db.execute(
        "UPDATE _alfred_file_text SET status = ?3, sha256 = ?4, text = ?5, error = ?6 WHERE module = ?1 AND file_id = ?2",
        params![module, file, status, sha256, text, error],
    )?;
    Ok(())
}
