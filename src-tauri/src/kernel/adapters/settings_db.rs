//! La base du poste : son fichier, son schéma et la table `settings`.

use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension};

use crate::kernel::app_db::Prepare;
use crate::kernel::error::AppResult;

/// Base ouverte, à jour, et dont les réglages se lisent.
pub(in crate::kernel) fn ready(path: &Path, prepare: Prepare) -> AppResult<Connection> {
    let db = Connection::open(path)?;
    prepare(&db)?;
    let mut settings = db.prepare("SELECT value FROM settings")?;
    settings.query_map([], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    drop(settings);
    Ok(db)
}

/// SQLite dit-il que le contenu du fichier est abîmé ?
pub(in crate::kernel) fn is_damaged(path: &Path) -> bool {
    use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
    match Connection::open(path).and_then(|db| db.query_row("PRAGMA quick_check(1)", [], |row| row.get::<_, String>(0))) {
        Ok(answer) => answer != "ok",
        Err(error) => matches!(error.sqlite_error_code(), Some(DatabaseCorrupt | NotADatabase)),
    }
}

/// Renomme la base abîmée, avec ses fichiers `-wal` et `-shm` : eux d’abord, une base neuve ne doit pas les lire.
pub(in crate::kernel) fn set_aside(path: &Path, kept: &Path) -> AppResult<()> {
    let beside = |path: &Path, suffix: &str| {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    };
    for suffix in ["-wal", "-shm"] {
        super::best_effort::missing_ok(std::fs::rename(beside(path, suffix), beside(kept, suffix)))?;
    }
    std::fs::rename(path, kept)?;
    Ok(())
}

/// Crée les tables propres à la base.
pub(in crate::kernel) fn create_tables(db: &Connection) -> AppResult<()> {
    db.execute_batch(
        "PRAGMA journal_mode = WAL;
         CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS grants (
           space TEXT NOT NULL, subject TEXT NOT NULL, resource TEXT NOT NULL, granted_at TEXT NOT NULL,
           PRIMARY KEY (space, subject, resource));
         CREATE TABLE IF NOT EXISTS journal (
           id INTEGER PRIMARY KEY AUTOINCREMENT, space TEXT NOT NULL, at TEXT NOT NULL, kind TEXT NOT NULL,
           subject TEXT NOT NULL, status TEXT NOT NULL, duration_ms INTEGER, summary TEXT NOT NULL, detail TEXT);
         CREATE INDEX IF NOT EXISTS journal_space_at ON journal (space, id DESC);
         CREATE TABLE IF NOT EXISTS conversations (
           id TEXT PRIMARY KEY, space TEXT NOT NULL, updated_at TEXT NOT NULL, data TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS conversations_space ON conversations (space, updated_at DESC);
         CREATE TABLE IF NOT EXISTS agent_page_specs (
             conversation TEXT PRIMARY KEY,
             space TEXT NOT NULL,
             module TEXT NOT NULL,
             page TEXT NOT NULL,
             spec TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS mockup_gates (conversation TEXT PRIMARY KEY, data TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS agent_scopes (
           conversation TEXT PRIMARY KEY, module TEXT NOT NULL, functions TEXT NOT NULL);",
    )?;
    // En-tête de chaque conversation (elle sans ses tours), écrit avec elle : lister les conversations ne relit plus
    // tout leur historique. Vide pour une ligne d’avant, rempli à la lecture suivante (`conversations::list`).
    let has_header: bool = db.prepare("SELECT 1 FROM pragma_table_info('conversations') WHERE name = 'header'")?.exists([])?;
    if !has_header {
        db.execute_batch("ALTER TABLE conversations ADD COLUMN header TEXT;")?;
    }
    Ok(())
}

pub(in crate::kernel) fn value(db: &Connection, key: &str) -> AppResult<Option<String>> {
    Ok(db.query_row("SELECT value FROM settings WHERE key = ?1", params![key], |row| row.get(0)).optional()?)
}

/// `false` : la clé existait, rien n’est écrit.
pub(in crate::kernel) fn insert_if_absent(db: &Connection, key: &str, value: &str) -> AppResult<bool> {
    Ok(db.execute("INSERT OR IGNORE INTO settings (key, value) VALUES (?1, ?2)", params![key, value])? == 1)
}

pub(in crate::kernel) fn put(db: &Connection, key: &str, value: &str) -> AppResult<()> {
    db.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub(in crate::kernel) fn delete(db: &Connection, key: &str) -> AppResult<()> {
    db.execute("DELETE FROM settings WHERE key = ?1", params![key])?;
    Ok(())
}
