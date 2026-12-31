//! Les fichiers d’un module sur le disque : sources des pages, des panneaux et de leurs imports.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Le texte du fichier.
pub(in crate::studio) fn read(path: &Path) -> std::io::Result<String> {
    std::fs::read_to_string(path)
}

/// Le texte du fichier ; `None` s’il ne se lit pas.
pub(in crate::studio) fn text(path: &Path) -> Option<String> {
    read(path).ok()
}

pub(in crate::studio) fn bytes(path: &Path) -> std::io::Result<Vec<u8>> {
    std::fs::read(path)
}

pub(in crate::studio) fn is_file(path: &Path) -> bool {
    path.is_file()
}

/// Un dossier, ou un lien vers un dossier.
pub(in crate::studio) fn is_folder(path: &Path) -> bool {
    path.is_dir()
}

/// Le chemin réel, liens suivis ; `None` si le fichier n’est pas là.
pub(in crate::studio) fn real_path(path: &Path) -> Option<PathBuf> {
    path.canonicalize().ok()
}

/// La date de dernière modification.
pub(in crate::studio) fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|meta| meta.modified()).ok()
}

/// Une entrée d’un dossier, liens non suivis.
pub(in crate::studio) struct Entry(std::fs::DirEntry);

impl Entry {
    pub(in crate::studio) fn path(&self) -> PathBuf {
        self.0.path()
    }

    pub(in crate::studio) fn name(&self) -> String {
        self.0.file_name().to_string_lossy().to_string()
    }

    /// Est un dossier ; `None` si le genre ne se lit pas.
    pub(in crate::studio) fn folder(&self) -> Option<bool> {
        self.0.file_type().map(|kind| kind.is_dir()).ok()
    }

    pub(in crate::studio) fn size(&self) -> Option<u64> {
        self.0.metadata().map(|meta| meta.len()).ok()
    }
}

/// Ce que contient le dossier ; vide s’il ne se lit pas.
pub(in crate::studio) fn entries(dir: &Path) -> Vec<Entry> {
    std::fs::read_dir(dir).map(|entries| entries.flatten().map(Entry).collect()).unwrap_or_default()
}
