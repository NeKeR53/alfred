//! Les fichiers de consignes et de réglages qu’Alfred garde pour ses sessions.

use std::path::Path;

/// Texte gardé à ce chemin.
pub(in crate::agents) fn kept(path: &Path) -> std::io::Result<String> {
    std::fs::read_to_string(path)
}

/// Garde ce texte, dossiers parents compris.
pub(in crate::agents) fn keep(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, text)
}

/// Retire le texte gardé à ce chemin.
pub(in crate::agents) fn discard(path: &Path) -> std::io::Result<()> {
    std::fs::remove_file(path)
}
