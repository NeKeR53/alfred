//! Le carnet d’un agent sur le disque : notes, scripts et règles. Sans rien décider.

use std::path::{Path, PathBuf};

use crate::kernel::error::AppResult;

pub(in crate::agents) fn read_note(path: &Path) -> std::io::Result<String> {
    std::fs::read_to_string(path)
}

pub(in crate::agents) fn write_note(path: &Path, content: &str) -> AppResult<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, content)?;
    Ok(())
}

/// Efface la note ; déjà absente, rien à faire.
pub(in crate::agents) fn erase_note(path: &Path) -> AppResult<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// La note existe et n’est pas vide.
pub(in crate::agents) fn has_content(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|meta| meta.len() > 0)
}

/// Les fichiers rangés directement dans `dir`, dans l’ordre du disque.
pub(in crate::agents) fn files_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries.flatten().map(|entry| entry.path()).filter(|path| path.is_file()).collect()
}

pub(in crate::agents) fn is_file(path: &Path) -> bool {
    path.is_file()
}

pub(in crate::agents) fn is_folder(path: &Path) -> bool {
    path.is_dir()
}

/// Les noms de ce que contient `dir`.
pub(in crate::agents) fn names_in(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries.flatten().filter_map(|entry| entry.file_name().into_string().ok()).collect()
}

/// Les fichiers de `root`, sur `depth` niveaux de sous-dossiers, que `wanted` retient : chemin relatif avec `/` et
/// taille, `limit` au plus.
pub(in crate::agents) fn files_below(root: &Path, depth: usize, limit: usize, wanted: fn(&str) -> bool) -> Vec<(String, u64)> {
    fn walk(root: &Path, dir: &Path, found: &mut Vec<(String, u64)>, level: usize, depth: usize, limit: usize, wanted: fn(&str) -> bool) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && level < depth {
                walk(root, &path, found, level + 1, depth, limit, wanted);
            } else if found.len() < limit {
                let relative = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                if !wanted(&relative) {
                    continue;
                }
                found.push((relative, entry.metadata().map(|meta| meta.len()).unwrap_or(0)));
            }
        }
    }
    let mut found = Vec::new();
    walk(root, root, &mut found, 0, depth, limit, wanted);
    found
}

pub(in crate::agents) fn modified(path: &Path) -> std::io::Result<std::time::SystemTime> {
    std::fs::metadata(path)?.modified()
}

pub(in crate::agents) fn note_bytes(path: &Path) -> std::io::Result<Vec<u8>> {
    std::fs::read(path)
}
