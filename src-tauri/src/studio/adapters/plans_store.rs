//! Les plans de mise en page gardés sur le disque.

use std::path::Path;

use crate::kernel::adapters::best_effort;

/// Écrit le plan et son dossier ; un échec est seulement noté au journal.
pub(in crate::studio) fn keep(file: &Path, text: Option<String>) {
    if let Some(parent) = file.parent() {
        best_effort::create_dir_all(parent);
    }
    if let Some(text) = text {
        best_effort::write(file, text);
    }
}

pub(in crate::studio) fn create_folder(file: &Path) -> std::io::Result<()> {
    match file.parent() {
        Some(parent) => std::fs::create_dir_all(parent),
        None => Ok(()),
    }
}

pub(in crate::studio) fn write(file: &Path, text: String) -> std::io::Result<()> {
    std::fs::write(file, text)
}
