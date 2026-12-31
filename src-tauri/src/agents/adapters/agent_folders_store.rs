//! La base des dossiers accordés (base d’Alfred), sans rien décider.

use std::path::Path;

use rusqlite::{params, Connection};

use crate::agents::agent_folders::GrantedFolder;
use crate::kernel::error::AppResult;

pub(in crate::agents) fn create_tables(db: &Connection) -> AppResult<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS agent_folders (
           space TEXT NOT NULL, agent TEXT NOT NULL, path TEXT NOT NULL, label TEXT NOT NULL, writable INTEGER NOT NULL,
           granted_at TEXT NOT NULL, granted_by TEXT NOT NULL, PRIMARY KEY (space, agent, path));
         -- Le chemin tel que l’utilisateur l’a donné, quand c’est un lien ou un lecteur monté vers `path`.
         CREATE TABLE IF NOT EXISTS agent_folder_links (
           space TEXT NOT NULL, agent TEXT NOT NULL, given TEXT NOT NULL, path TEXT NOT NULL, PRIMARY KEY (space, agent, given));",
    )?;
    Ok(())
}

pub(in crate::agents) fn set_link(db: &Connection, space: &str, agent: &str, given: &Path, path: &Path) -> AppResult<()> {
    db.execute(
        "INSERT OR REPLACE INTO agent_folder_links (space, agent, given, path) VALUES (?1, ?2, ?3, ?4)",
        params![space, agent, given.to_string_lossy(), path.to_string_lossy()],
    )?;
    Ok(())
}

/// (chemin donné, écriture, vrai chemin) des dossiers encore accordés.
pub(in crate::agents) fn links(db: &Connection, space: &str, agent: &str) -> AppResult<Vec<(String, bool, String)>> {
    let mut statement = db.prepare(
        "SELECT l.given, f.writable, f.path FROM agent_folder_links l JOIN agent_folders f
         ON f.space = l.space AND f.agent = l.agent AND f.path = l.path WHERE l.space = ?1 AND l.agent = ?2 ORDER BY l.given",
    )?;
    let rows = statement.query_map(params![space, agent], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? != 0, row.get::<_, String>(2)?)))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub(in crate::agents) fn folders(db: &Connection, space: &str, agent: &str) -> AppResult<Vec<GrantedFolder>> {
    let mut statement = db.prepare(
        "SELECT path, label, writable, granted_at, granted_by FROM agent_folders WHERE space = ?1 AND agent = ?2 ORDER BY path",
    )?;
    let rows = statement.query_map(params![space, agent], |row| {
        Ok(GrantedFolder {
            path: row.get(0)?,
            label: row.get(1)?,
            writable: row.get::<_, i64>(2)? != 0,
            granted_at: row.get(3)?,
            granted_by: row.get(4)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub(in crate::agents) fn delete_folders(db: &Connection, space: &str, agent: &str) -> AppResult<()> {
    db.execute("DELETE FROM agent_folders WHERE space = ?1 AND agent = ?2", params![space, agent])?;
    Ok(())
}

pub(in crate::agents) fn delete_links(db: &Connection, space: &str, agent: &str) -> AppResult<()> {
    db.execute("DELETE FROM agent_folder_links WHERE space = ?1 AND agent = ?2", params![space, agent])?;
    Ok(())
}

pub(in crate::agents) fn insert_folder(db: &Connection, space: &str, agent: &str, folder: &GrantedFolder) -> AppResult<()> {
    db.execute(
        "INSERT INTO agent_folders (space, agent, path, label, writable, granted_at, granted_by) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![space, agent, folder.path, folder.label, folder.writable as i64, folder.granted_at, folder.granted_by],
    )?;
    Ok(())
}

/// Ajoute le dossier ; s’il y est déjà, seul son niveau change.
pub(in crate::agents) fn upsert_folder(db: &Connection, space: &str, agent: &str, folder: &GrantedFolder) -> AppResult<()> {
    db.execute(
        "INSERT INTO agent_folders (space, agent, path, label, writable, granted_at, granted_by) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (space, agent, path) DO UPDATE SET writable = excluded.writable",
        params![space, agent, folder.path, folder.label, folder.writable as i64, folder.granted_at, folder.granted_by],
    )?;
    Ok(())
}
