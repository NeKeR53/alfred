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

/// Retire ce texte ; son absence n’est pas une erreur.
pub(in crate::agents) fn discard_if_there(path: &Path) -> std::io::Result<()> {
    crate::kernel::adapters::best_effort::missing_ok(discard(path))
}

/// Retire ce fichier sans rien attendre : un échec est seulement noté.
pub(in crate::agents) fn forget(path: &Path) {
    crate::kernel::adapters::best_effort::remove_file(path);
}
