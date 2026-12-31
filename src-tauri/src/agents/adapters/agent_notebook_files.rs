//! Le carnet d’un agent sur le disque : notes, scripts et règles. Sans rien décider.

use std::path::{Path, PathBuf};

use crate::kernel::error::AppResult;

pub(in crate::agents) fn read_note(path: &Path) -> std::io::Result<String> {
    std::fs::read_to_string(path)
}

pub(in crate::agents) fn write_note(path: &Path, content: &str) -> AppResult<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, content)?;
    Ok(())
}

/// Efface la note ; déjà absente, rien à faire.
pub(in crate::agents) fn erase_note(path: &Path) -> AppResult<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// La note existe et n’est pas vide.
pub(in crate::agents) fn has_content(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|meta| meta.len() > 0)
}

/// Les fichiers rangés directement dans `dir`, dans l’ordre du disque.
pub(in crate::agents) fn files_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries.flatten().map(|entry| entry.path()).filter(|path| path.is_file()).collect()
}
