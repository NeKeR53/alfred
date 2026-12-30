//! La base SQLite de l’espace (`.alfred/data.sqlite`) : son ouverture et ce que ses lecteurs partagent. Les requêtes d’un
//! module, les migrations et leurs droits restent à `space_db`, derrière le contrat (`space::api::SpaceDatabase`).

use rusqlite::Connection;

use super::{Space, LOCAL_DIR};
use crate::kernel::error::AppResult;

#[cfg(test)]
thread_local! {
    /// Ouvertures de la base par cet essai.
    pub static OPENED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Space {
    /// La base de l’espace, prête à servir. L’auteur des écritures est Alfred (`set_actor` pour un autre).
    pub fn open_database(&self) -> AppResult<Connection> {
        #[cfg(test)]
        OPENED.with(|opened| opened.set(opened.get() + 1));
        std::fs::create_dir_all(self.root.join(LOCAL_DIR))?;
        let db = Connection::open(self.root.join(LOCAL_DIR).join("data.sqlite"))?;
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
        // Auteur des écritures, lu par les déclencheurs de l’historique : Alfred lui-même, sauf si l’appel le précise.
        set_actor(&db, "alfred")?;
        Ok(db)
    }
}

/// Fixe l’auteur rendu par `alfred_actor()` sur cette connexion.
pub fn set_actor(db: &Connection, actor: &str) -> AppResult<()> {
    use rusqlite::functions::FunctionFlags;
    let actor = actor.to_string();
    db.create_scalar_function("alfred_actor", 0, FunctionFlags::SQLITE_UTF8, move |_| Ok(actor.clone()))?;
    Ok(())
}

/// Empreinte d’une migration, insensible aux fins de ligne et aux espaces en fin de fichier.
pub fn checksum(sql: &str) -> String {
    use sha2::{Digest, Sha256};
    let normalized = sql.replace("\r\n", "\n");
    crate::kernel::hex::encode(&Sha256::digest(normalized.trim_end().as_bytes()))
}

/// Préfixe des tables d’un module : son identifiant, tirets remplacés (un nom SQL n’en accepte pas sans guillemets).
pub fn table_prefix(module: &str) -> String {
    format!("{}_", module.replace('-', "_"))
}

/// Tables du module qui ne sont à aucun module plus précis (celles de « suivi-ajouts » ne sont pas à « suivi »).
pub fn owned_tables(db: &Connection, space: &Space, module: &str) -> AppResult<Vec<String>> {
    let own = table_prefix(module);
    let longer: Vec<String> =
        space.module_ids().iter().map(|id| table_prefix(id)).filter(|prefix| prefix.len() > own.len()).collect();
    let mut statement = db.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
    let tables: Vec<String> = statement.query_map([], |row| row.get(0))?.filter_map(Result::ok).collect();
    Ok(tables
        .into_iter()
        .filter(|table| {
            table.starts_with(&own) && !longer.iter().any(|other| other.starts_with(&own) && table.starts_with(other.as_str()))
        })
        .collect())
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationProblem {
    pub module: String,
    pub file: String,
    pub message: String,
}
