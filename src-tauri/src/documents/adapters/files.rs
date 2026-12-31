//! Les fichiers que la lecture des documents pose et relit sur le disque.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// La taille d’un fichier et sa dernière modification.
pub(in crate::documents) struct Stamp {
    pub len: u64,
    pub modified: Option<SystemTime>,
}

pub(in crate::documents) fn stamp(path: &Path) -> std::io::Result<Stamp> {
    std::fs::metadata(path).map(|meta| Stamp { len: meta.len(), modified: meta.modified().ok() })
}

pub(in crate::documents) fn is_file(path: &Path) -> bool {
    path.is_file()
}

/// Les entrées directes d’un dossier ; aucune s’il ne se lit pas.
pub(in crate::documents) fn children(dir: &Path) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    read.flatten().map(|entry| entry.path()).collect()
}

pub(in crate::documents) fn content(path: impl AsRef<Path>) -> std::io::Result<Vec<u8>> {
    std::fs::read(path)
}

pub(in crate::documents) fn text(path: &Path) -> std::io::Result<String> {
    std::fs::read_to_string(path)
}

pub(in crate::documents) fn write(path: &Path, content: impl AsRef<[u8]>) -> std::io::Result<()> {
    std::fs::write(path, content)
}

pub(in crate::documents) fn create_folder(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

pub(in crate::documents) fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::rename(from, to)
}

/// Écrit un fichier de cache, dossier compris ; un échec est noté au journal.
pub(in crate::documents) fn keep(dir: &Path, file: &Path, content: String) {
    crate::kernel::adapters::best_effort::create_dir_all(dir);
    crate::kernel::adapters::best_effort::write(file, content);
}

/// Le dossier temporaire du poste, suivi de `name`.
pub(in crate::documents) fn temporary(name: &str) -> PathBuf {
    std::env::temp_dir().join(name)
}

/// Un fichier passager, retiré quand il est abandonné.
pub(in crate::documents) struct TempFile(pub PathBuf);

impl TempFile {
    pub fn new(name: &str, content: &[u8]) -> std::io::Result<Self> {
        let path = temporary(name);
        std::fs::write(&path, content)?;
        Ok(Self(path))
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        crate::kernel::adapters::best_effort::remove_file(&self.0);
    }
}

/// Un dossier passager, retiré avec son contenu quand il est abandonné.
pub(in crate::documents) struct TempFolder(pub PathBuf);

impl TempFolder {
    pub fn new(name: &str) -> std::io::Result<Self> {
        let path = temporary(name);
        std::fs::create_dir_all(&path)?;
        Ok(Self(path))
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        crate::kernel::adapters::best_effort::remove_dir_all(&self.0);
    }
}
