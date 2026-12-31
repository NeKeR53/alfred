//! Le dossier des librairies d’un module sur le disque.

use std::path::Path;

use crate::kernel::adapters::best_effort;

/// Le texte du fichier ; `None` s’il n’existe pas.
pub(in crate::studio) fn read_if_exists(path: &Path) -> std::io::Result<Option<String>> {
    best_effort::read_if_exists(path)
}

/// Retire le dossier ; absent, rien à faire.
pub(in crate::studio) fn remove(dir: &Path) -> std::io::Result<()> {
    best_effort::missing_ok(std::fs::remove_dir_all(dir))
}

/// Refait le dossier avec ces seuls fichiers : (nom, contenu), écrits dans l’ordre donné.
pub(in crate::studio) fn write_fresh<'a>(dir: &Path, files: impl Iterator<Item = (&'a str, &'a str)>) -> std::io::Result<()> {
    remove(dir)?;
    std::fs::create_dir_all(dir)?;
    for (name, content) in files {
        std::fs::write(dir.join(name), content)?;
    }
    Ok(())
}

/// Met `staging` à la place de `dir`.
pub(in crate::studio) fn replace(staging: &Path, dir: &Path) -> std::io::Result<()> {
    if dir.exists() {
        std::fs::remove_dir_all(dir)?;
    }
    std::fs::rename(staging, dir)
}

/// Retire ce qui reste d’une écriture ratée ; un échec est seulement noté au journal.
pub(in crate::studio) fn discard(dir: &Path) {
    best_effort::remove_dir_all(dir);
}
