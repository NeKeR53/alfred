//! Le dossier de l’espace sur le disque.

use std::path::Path;

/// Les sous-dossiers de `dir` qui contiennent le fichier `file`. Aucun si `dir` ne se lit pas.
pub(in crate::kernel) fn folders_with(dir: &Path, file: &str) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries.flatten().filter(|entry| entry.path().join(file).is_file()).filter_map(|entry| entry.file_name().into_string().ok()).collect()
}
