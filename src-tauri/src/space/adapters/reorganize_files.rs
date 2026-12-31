//! Les fichiers des modules qu’une fusion ou une scission déplace.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Fichiers d’un dossier, chemins relatifs ; les liens symboliques sont ignorés.
pub(in crate::space) fn files_under(dir: &Path) -> Vec<PathBuf> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                walk(root, &path, out);
            } else if meta.is_file() {
                if let Ok(relative) = path.strip_prefix(root) {
                    out.push(relative.to_path_buf());
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

pub(in crate::space) fn is_folder(path: &Path) -> bool {
    path.is_dir()
}

pub(in crate::space) fn is_file(path: &Path) -> bool {
    path.is_file()
}

pub(in crate::space) fn taken(path: &Path) -> bool {
    path.exists()
}

/// Le texte d’un fichier à réécrire ; `None` s’il ne se lit pas.
pub(in crate::space) fn source(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok()
}

pub(in crate::space) fn write(path: &Path, text: &str) -> io::Result<()> {
    fs::write(path, text)
}

pub(in crate::space) fn make_folder(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)
}

pub(in crate::space) fn make_parent(path: &Path) -> io::Result<()> {
    path.parent().map_or(Ok(()), fs::create_dir_all)
}

pub(in crate::space) fn move_file(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)
}

pub(in crate::space) fn copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::copy(from, to).map(drop)
}

/// Retire un fichier parti ailleurs.
pub(in crate::space) fn take_away(path: &Path) -> io::Result<()> {
    fs::remove_file(path)
}

/// Retire le dossier d’un module absorbé.
pub(in crate::space) fn remove_module(dir: &Path) -> io::Result<()> {
    fs::remove_dir_all(dir)
}

/// Un fichier facultatif : absent, `None` ; illisible, l’erreur.
pub(in crate::space) fn text_if_present(path: &Path) -> io::Result<Option<String>> {
    crate::kernel::adapters::best_effort::read_if_exists(path)
}

/// Efface un fichier au mieux ; un échec est noté au journal.
pub(in crate::space) fn discard(path: &Path) {
    crate::kernel::adapters::best_effort::remove_file(path);
}
