//! Les fichiers d’une automatisation : le code des scripts qu’elle lance et le dossier de travail d’un passage.

use std::path::Path;

use crate::kernel::error::AppResult;

pub(in crate::automations) fn script_code(file: &Path) -> Option<String> {
    std::fs::read_to_string(file).ok()
}

pub(in crate::automations) fn script_bytes(file: &Path) -> Option<Vec<u8>> {
    std::fs::read(file).ok()
}

pub(in crate::automations) fn has_script(file: &Path) -> bool {
    file.exists()
}

/// Écrit le script de départ, ses dossiers créés au besoin.
pub(in crate::automations) fn write_script(file: &Path, code: &str) -> AppResult<()> {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    Ok(std::fs::write(file, code)?)
}

pub(in crate::automations) fn create_passage_folder(folder: &Path) -> AppResult<()> {
    Ok(std::fs::create_dir_all(folder)?)
}
