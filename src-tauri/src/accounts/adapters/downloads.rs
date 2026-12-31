//! Les fichiers d’un téléchargement en cours.

use std::path::Path;
use std::time::Duration;

pub(in crate::accounts) fn create_folder(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

/// Retire de `dir` les fichiers modifiés il y a plus de `age`.
pub(in crate::accounts) fn remove_older_than(dir: &Path, age: Duration) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|elapsed| elapsed > age);
        if old {
            crate::kernel::adapters::best_effort::remove_file(&entry.path());
        }
    }
}

/// Fichier en cours d’écriture : retiré s’il n’est pas terminé (`done` faux).
pub(in crate::accounts) struct Partial {
    pub path: std::path::PathBuf,
    pub done: bool,
}

impl Drop for Partial {
    fn drop(&mut self) {
        if !self.done {
            crate::kernel::adapters::best_effort::remove_file(&self.path);
        }
    }
}

pub(in crate::accounts) async fn create(path: &Path) -> std::io::Result<tokio::fs::File> {
    tokio::fs::File::create(path).await
}

/// Met le fichier terminé sous son nom.
pub(in crate::accounts) async fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    tokio::fs::rename(from, to).await
}
