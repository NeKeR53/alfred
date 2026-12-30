//! Stockage de la réorganisation : accords, tables des modules et ce qui les désigne dans la base d’Alfred.

use std::collections::BTreeSet;

use rusqlite::{params, Connection};

use crate::kernel::error::AppResult;

pub(super) type Db = Connection;

/// Accords d’un espace : sujet, ressource, date.
pub(super) fn grants(db: &Db, space: &str) -> AppResult<Vec<(String, String, String)>> {
    let mut statement =
        db.prepare("SELECT subject, resource, granted_at FROM grants WHERE space = ?1")?;
    let rows =
        statement.query_map([space], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
    Ok(rows.filter_map(Result::ok).collect())
}

pub(super) fn add_grant(db: &Db, space: &str, subject: &str, resource: &str, granted_at: &str) -> AppResult<()> {
    db.execute(
        "INSERT OR IGNORE INTO grants (space, subject, resource, granted_at) VALUES (?1, ?2, ?3, ?4)",
        params![space, subject, resource, granted_at],
    )?;
    Ok(())
}

pub(super) fn remove_grant(db: &Db, space: &str, subject: &str, resource: &str) -> AppResult<()> {
    db.execute(
        "DELETE FROM grants WHERE space = ?1 AND subject = ?2 AND resource = ?3",
        params![space, subject, resource],
    )?;
    Ok(())
}

pub(super) fn lowercase_names(db: &Db) -> AppResult<BTreeSet<String>> {
    let mut statement = db.prepare("SELECT lower(name) FROM sqlite_master")?;
    let names = statement.query_map([], |row| row.get::<_, String>(0))?;
    Ok(names.filter_map(Result::ok).collect())
}

pub(super) fn all_names(db: &Db) -> AppResult<Vec<String>> {
    let mut statement = db.prepare("SELECT name FROM sqlite_master")?;
    let names = statement.query_map([], |row| row.get::<_, String>(0))?;
    Ok(names.filter_map(Result::ok).collect())
}

/// Les tables que `table` référence par clé étrangère.
pub(super) fn referenced_by(db: &Db, table: &str) -> AppResult<Vec<String>> {
    let mut statement = db.prepare("SELECT \"table\" FROM pragma_foreign_key_list(?1)")?;
    let parents = statement
        .query_map([table], |row| row.get(0))?
        .filter_map(Result::ok)
        .collect();
    Ok(parents)
}

/// Type, nom, table et SQL de chaque objet déclaré, les tables d’abord.
pub(super) fn declarations(db: &Db) -> AppResult<Vec<(String, String, String, String)>> {
    let mut statement = db.prepare(
        "SELECT type, name, tbl_name, sql FROM sqlite_master WHERE sql IS NOT NULL ORDER BY CASE type WHEN 'table' THEN 0 ELSE 1 END, rowid",
    )?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .filter_map(Result::ok)
        .collect();
    Ok(rows)
}

/// Tout ou rien : la transaction s’annule à la première erreur.
fn in_transaction(db: &Db, work: impl FnOnce() -> AppResult<()>) -> AppResult<()> {
    let done = (|| -> AppResult<()> {
        db.execute_batch("BEGIN;")?;
        work()?;
        db.execute_batch("COMMIT;")?;
        Ok(())
    })();
    if done.is_err() {
        let _ = db.execute_batch("ROLLBACK;");
    }
    done
}

fn rename_tables(db: &Db, renames: &[(String, String)]) -> AppResult<()> {
    for (old, new) in renames {
        db.execute(&format!("ALTER TABLE \"{old}\" RENAME TO \"{new}\""), [])?;
    }
    Ok(())
}

fn mark_applied(db: &Db, module: &str, file: &str, checksum: &str) -> AppResult<()> {
    db.execute(
        "INSERT INTO _alfred_migrations (module, name, applied_at, checksum) VALUES (?1, ?2, ?3, ?4)",
        params![module, file, crate::kernel::app_db::now(), checksum],
    )?;
    Ok(())
}

/// Les tables de `source` passent à `target`, avec les migrations écrites pour elles (nom, empreinte).
pub(super) fn absorb_tables(
    db: &Db,
    source: &str,
    target: &str,
    renames: &[(String, String)],
    written: &[(String, String)],
) -> AppResult<()> {
    in_transaction(db, || {
        rename_tables(db, renames)?;
        db.execute("DELETE FROM _alfred_migrations WHERE module = ?1", [source])?;
        for (name, digest) in written {
            mark_applied(db, target, name, digest)?;
        }
        Ok(())
    })
}

/// Renomme les tables, recrée leurs index et déclencheurs (mot-clé, ancien nom, nouveau SQL) et note les migrations
/// (module, nom, empreinte) comme appliquées.
pub(super) fn split_tables(
    db: &Db,
    renames: &[(String, String)],
    recreated: &[(&str, &str, String)],
    marks: &[(&str, &str, String)],
) -> AppResult<()> {
    in_transaction(db, || {
        rename_tables(db, renames)?;
        for (keyword, name, sql) in recreated {
            db.execute(&format!("DROP {keyword} \"{name}\""), [])?;
            db.execute_batch(sql)?;
        }
        for (module, file, checksum) in marks {
            mark_applied(db, module, file, checksum)?;
        }
        Ok(())
    })
}

/// Après une fusion, la base d’Alfred désigne le module d’accueil. Une ligne qui ne suit pas ne l’arrête pas.
pub(super) fn follow_merge(db: &Db, space: &str, source: &str, target: &str, schedules: &[(String, String)]) {
    for (old, new) in schedules {
        let _ = db.execute(
            "UPDATE OR IGNORE schedule_state SET schedule = ?3 WHERE space = ?1 AND schedule = ?2",
            params![space, old, new],
        );
    }
    let _ = db.execute(
        "UPDATE agent_scopes SET module = ?2 WHERE module = ?1",
        params![source, target],
    );
    let _ = db.execute(
        "UPDATE agent_page_specs SET module = ?2, page = ?2 || substr(page, length(?1) + 1) WHERE module = ?1 AND space = ?3",
        params![source, target, space],
    );
}
