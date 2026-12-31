//! Les fichiers du dossier de la mémoire.

use std::fs;
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};

use crate::kernel::adapters::{atomic, best_effort};
use crate::kernel::error::AppResult;

/// Écrit le fichier en une fois, dossiers compris.
pub fn save(path: &Path, content: &str) -> AppResult<()> {
    atomic::write_atomic(path, content)
}

/// Ajoute `line` à la fin ; un fichier neuf commence par `header`.
pub fn add_line(path: &Path, header: &str, line: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let new = !path.exists();
    let mut file = fs::OpenOptions::new().create(true).append(true).open(path)?;
    if new {
        file.write_all(header.as_bytes())?;
    }
    file.write_all(line.as_bytes())
}

pub fn content(path: &Path) -> io::Result<String> {
    fs::read_to_string(path)
}

/// Absent : `None`.
pub fn content_if_present(path: &Path) -> io::Result<Option<String>> {
    best_effort::read_if_exists(path)
}

/// Les `bytes` premiers octets d’un fichier ; absent : `None`.
pub fn head(path: &Path, bytes: u64) -> io::Result<Option<String>> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut head = Vec::new();
    file.take(bytes).read_to_end(&mut head)?;
    Ok(Some(String::from_utf8_lossy(&head).into_owned()))
}

/// Date de modification (millisecondes) et taille.
#[derive(Debug, Clone, Copy)]
pub struct Stamp {
    pub mtime: u64,
    pub size: u64,
}

pub fn stamp(path: &Path) -> Option<Stamp> {
    let meta = fs::metadata(path).ok()?;
    let mtime = meta.modified().ok().and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok()).map(|duration| duration.as_millis() as u64).unwrap_or(0);
    Some(Stamp { mtime, size: meta.len() })
}

pub fn remove(path: &Path) -> io::Result<()> {
    fs::remove_file(path)
}

pub fn remove_if_present(path: &Path) -> io::Result<()> {
    best_effort::missing_ok(fs::remove_file(path))
}

pub fn remove_folder(path: &Path) -> io::Result<()> {
    fs::remove_dir_all(path)
}

pub fn remove_folder_if_present(path: &Path) -> io::Result<()> {
    best_effort::missing_ok(fs::remove_dir_all(path))
}

pub fn create_folder(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)
}

pub fn is_document(path: &Path) -> bool {
    path.is_file()
}

pub fn is_folder(path: &Path) -> bool {
    path.is_dir()
}

/// Un fichier ou un dossier est déjà à cette place.
pub fn taken(path: &Path) -> bool {
    path.exists()
}

/// Les deux existent, et `path`, liens suivis, n’est pas sous `root`.
pub fn leads_outside(path: &Path, root: &Path) -> bool {
    matches!((fs::canonicalize(path), fs::canonicalize(root)), (Ok(real), Ok(root)) if !real.starts_with(&root))
}

/// Ce qu’un dossier contient : nom et chemin ; absent ou illisible : rien.
pub fn entries(dir: &Path) -> Vec<(String, PathBuf)> {
    fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| (entry.file_name().to_string_lossy().to_string(), entry.path())).collect()
}

/// Les fichiers sous `root`, jusqu’à `depth` dossiers de profondeur, sans les noms cachés ni les liens : nom et chemin.
pub fn visible_files(root: &Path, depth: usize) -> Vec<(String, PathBuf)> {
    fn walk(dir: &Path, found: &mut Vec<(String, PathBuf)>, left: usize) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let path = entry.path();
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                if left > 0 {
                    walk(&path, found, left - 1);
                }
            } else if kind.is_file() {
                found.push((name, path));
            }
        }
    }
    let mut found = Vec::new();
    walk(root, &mut found, depth);
    found
}
