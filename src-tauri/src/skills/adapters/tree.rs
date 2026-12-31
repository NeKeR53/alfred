//! Parcourir un dossier entrée par entrée ; qui parcourt choisit où descendre et quand s’arrêter.

use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::skills) enum Kind {
    Folder,
    File,
    /// Lien symbolique, ou type illisible.
    Other,
}

pub(in crate::skills) struct Entry {
    /// Dossiers entre la racine et cette entrée.
    pub depth: usize,
    pub name: String,
    pub path: PathBuf,
    pub kind: Kind,
}

pub(in crate::skills) enum Step {
    Next,
    /// Descendre dans ce dossier.
    Enter,
    Stop,
}

pub(in crate::skills) fn walk(root: &Path, mut visit: impl FnMut(&Entry) -> Step) {
    let mut waiting = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = waiting.pop() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let kind = match entry.file_type() {
                Ok(kind) if kind.is_dir() => Kind::Folder,
                Ok(kind) if kind.is_file() => Kind::File,
                _ => Kind::Other,
            };
            let entry = Entry { depth, name: entry.file_name().to_string_lossy().into_owned(), path: entry.path(), kind };
            match visit(&entry) {
                Step::Next => {}
                Step::Enter => waiting.push((entry.path, depth + 1)),
                Step::Stop => return,
            }
        }
    }
}
