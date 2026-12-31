//! Le dossier des thèmes sur le disque.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::kernel::error::AppResult;

/// Ce que le dossier contient.
pub(in crate::space) fn entries(folder: &Path) -> io::Result<Vec<PathBuf>> {
    Ok(fs::read_dir(folder)?.filter_map(|entry| entry.ok().map(|entry| entry.path())).collect())
}

pub(in crate::space) struct Facts {
    pub folder: bool,
    pub bytes: u64,
}

/// Ce qu’est un fichier choisi par l’utilisateur, avant de le lire.
pub(in crate::space) fn facts(path: &Path) -> io::Result<Facts> {
    let metadata = fs::metadata(path)?;
    Ok(Facts { folder: metadata.is_dir(), bytes: metadata.len() })
}

pub(in crate::space) fn text(path: &Path) -> io::Result<String> {
    fs::read_to_string(path)
}

/// Écrit un fichier d’un bloc : il n’est jamais lu à moitié.
pub(in crate::space) fn write(path: &Path, content: &str) -> AppResult<()> {
    crate::kernel::adapters::atomic::write_atomic(path, content)
}

pub(in crate::space) fn remove(path: &Path) -> io::Result<()> {
    fs::remove_file(path)
}
