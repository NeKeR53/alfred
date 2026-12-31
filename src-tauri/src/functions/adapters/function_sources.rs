//! Les fichiers de code des fonctions, dans leur module.

use std::path::Path;

use crate::kernel::error::AppResult;

/// Le dossier où la fonction s’écrira.
pub(in crate::functions) fn make_room(file: &Path) -> AppResult<()> {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    Ok(())
}

/// Retire le fichier ; un fichier déjà absent n’est pas une erreur.
pub(in crate::functions) fn delete(file: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(file) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

pub(in crate::functions) fn read(file: &Path) -> Option<String> {
    std::fs::read_to_string(file).ok()
}
