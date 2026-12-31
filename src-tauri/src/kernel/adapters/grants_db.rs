//! La table `grants` de la base du poste : les accords de permission.

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;

use crate::kernel::error::AppResult;

pub(in crate::kernel) fn exists(db: &Connection, space: &str, subject: &str, resource: &str) -> AppResult<bool> {
    Ok(db
        .query_row(
            "SELECT 1 FROM grants WHERE space = ?1 AND subject = ?2 AND resource = ?3",
            params![space, subject, resource],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

pub(in crate::kernel) fn insert(db: &Connection, space: &str, subject: &str, resource: &str, at: &str) -> AppResult<()> {
    db.execute(
        "INSERT OR IGNORE INTO grants (space, subject, resource, granted_at) VALUES (?1, ?2, ?3, ?4)",
        params![space, subject, resource, at],
    )?;
    Ok(())
}

pub(in crate::kernel) fn delete(db: &Connection, space: &str, subject: &str, resource: &str) -> AppResult<()> {
    db.execute(
        "DELETE FROM grants WHERE space = ?1 AND subject = ?2 AND resource = ?3",
        params![space, subject, resource],
    )?;
    Ok(())
}

/// Retire tous les accords d’un module : ceux de ses pages, de ses panneaux et de ses fonctions. Un module installé
/// plus tard sous le même identifiant repart de zéro.
pub(in crate::kernel) fn delete_of_module(db: &Connection, space: &str, module: &str) -> AppResult<()> {
    let escaped = like_escape(module);
    // Les accords que le module a reçus (ses pages, ses fonctions)… et ceux que d’autres ont reçus sur ses
    // fonctions : un module recréé sous le même identifiant ne doit hériter d’aucun des deux.
    db.execute(
        "DELETE FROM grants WHERE space = ?1
           AND (subject LIKE ?2 ESCAPE '\\' OR subject = ?3 OR resource LIKE ?4 ESCAPE '\\')",
        params![space, format!("page:{escaped}/%"), format!("function:{module}/*"), format!("function:{escaped}/%")],
    )?;
    Ok(())
}

/// Oublie les accords portant sur une ressource retirée (une fonction supprimée) : celle qui reprendrait son nom
/// redemandera.
pub(in crate::kernel) fn delete_on_resource(db: &Connection, space: &str, resource: &str) -> AppResult<()> {
    db.execute("DELETE FROM grants WHERE space = ?1 AND resource = ?2", params![space, resource])?;
    Ok(())
}

/// Retire les accords d’une page (et de son panneau, qui les partage).
pub(in crate::kernel) fn delete_of_subject(db: &Connection, space: &str, subject: &str) -> AppResult<()> {
    db.execute("DELETE FROM grants WHERE space = ?1 AND subject = ?2", params![space, subject])?;
    Ok(())
}

fn like_escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

pub(in crate::kernel) fn list(db: &Connection, space: &str) -> AppResult<Vec<Value>> {
    let mut statement =
        db.prepare("SELECT subject, resource, granted_at FROM grants WHERE space = ?1 ORDER BY subject, resource")?;
    let rows = statement.query_map(params![space], |row| {
        Ok(serde_json::json!({
            "subject": row.get::<_, String>(0)?,
            "resource": row.get::<_, String>(1)?,
            "grantedAt": row.get::<_, String>(2)?,
        }))
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}
