//! Le fichier de la base d’un espace : son ouverture, son schéma commun, ses tables.

use std::path::Path;

use rusqlite::Connection;

use crate::kernel::error::AppResult;

/// Ouvre (ou crée) la base du dossier local, avec la table des migrations.
pub(in crate::kernel) fn open(local_dir: &Path) -> AppResult<Connection> {
        std::fs::create_dir_all(local_dir)?;
        let db = Connection::open(local_dir.join("data.sqlite"))?;
        db.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;
             CREATE TABLE IF NOT EXISTS _alfred_migrations (
               module TEXT NOT NULL, name TEXT NOT NULL, applied_at TEXT NOT NULL, PRIMARY KEY (module, name));",
        )?;
        // Empreinte du fichier appliqué : une migration réécrite après coup est signalée au lieu d’être ignorée.
        let has_checksum = |db: &Connection| -> AppResult<bool> {
            Ok(db.prepare("SELECT 1 FROM pragma_table_info('_alfred_migrations') WHERE name = 'checksum'")?.exists([])?)
        };
        if !has_checksum(&db)? {
            // Deux ouvertures en même temps peuvent toutes deux voir la colonne absente : celle qui arrive en second la
            // trouve ajoutée par l’autre (« duplicate column name »), ce n’est pas une erreur.
            if let Err(error) = db.execute_batch("ALTER TABLE _alfred_migrations ADD COLUMN checksum TEXT;") {
                if !has_checksum(&db)? {
                    return Err(error.into());
                }
            }
        }
        Ok(db)
}

pub(in crate::kernel) fn table_names(db: &Connection) -> AppResult<Vec<String>> {
    let mut statement = db.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
    let names = statement.query_map([], |row| row.get(0))?.filter_map(Result::ok).collect();
    Ok(names)
}
