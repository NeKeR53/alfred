//! Les fiches des modules d’un espace, telles qu’elles sont écrites.

use std::path::Path;

/// Identifiant et texte de la fiche de chaque module de `modules`. Un dossier sans fiche est laissé ; `None` : un
/// dossier ou une fiche ne se lit pas.
pub(in crate::ai) fn read(modules: &Path, file: &str) -> Option<Vec<(String, String)>> {
    let mut manifests = Vec::new();
    for dir in std::fs::read_dir(modules).ok()? {
        let dir = dir.ok()?;
        match std::fs::read_to_string(dir.path().join(file)) {
            Ok(text) => manifests.push((dir.file_name().to_string_lossy().into_owned(), text)),
            Err(error) if matches!(error.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => {}
            Err(_) => return None,
        }
    }
    Some(manifests)
}
