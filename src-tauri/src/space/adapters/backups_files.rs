//! Les copies sur le disque : ce que `backups` lit, copie et efface.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub(in crate::space) fn is_folder(path: &Path) -> bool {
    path.is_dir()
}

pub(in crate::space) fn is_file(path: &Path) -> bool {
    path.is_file()
}

pub(in crate::space) fn taken(path: &Path) -> bool {
    path.exists()
}

pub(in crate::space) fn holds_something(folder: &Path) -> bool {
    fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_some())
}

pub(in crate::space) fn make_folder(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)
}

pub(in crate::space) fn copy_folder(from: &Path, to: &Path) -> io::Result<()> {
    crate::platform::files::copy_dir(from, to)
}

pub(in crate::space) fn remove_folder(path: &Path) -> io::Result<()> {
    fs::remove_dir_all(path)
}

/// Les réglages des sauvegardes, dans le dossier local de l’espace.
pub(in crate::space) fn store_settings(local: &Path, name: &str, text: &str) -> io::Result<()> {
    fs::create_dir_all(local)?;
    fs::write(local.join(name), text)
}

pub(in crate::space) fn write_manifest_of_copy(copy: &Path, name: &str, text: &str) -> io::Result<()> {
    fs::write(copy.join(name), text)
}

/// La fiche de chaque copie rangée sous `root`.
pub(in crate::space) fn copy_manifests(root: &Path, name: &str) -> Vec<String> {
    let Ok(entries) = fs::read_dir(root) else { return Vec::new() };
    entries.flatten().filter_map(|entry| fs::read_to_string(entry.path().join(name)).ok()).collect()
}

pub(in crate::space) fn size_of(path: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(path) else { return 0 };
    entries
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => size_of(&entry.path()),
            _ => entry.metadata().map(|meta| meta.len()).unwrap_or(0),
        })
        .sum()
}

/// Fichiers d’un module : un dossier par fichier (`<id>/<nom>` et `meta.json`).
pub(in crate::space) fn count_folders(dir: &Path) -> usize {
    fs::read_dir(dir).map(|entries| entries.flatten().filter(|entry| entry.path().is_dir()).count()).unwrap_or(0)
}

/// Chemins relatifs (avec `/`) et chemins complets de tous les fichiers sous `dir`.
pub(in crate::space) fn files_of(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut found = Vec::new();
    walk(dir, "", &mut found);
    found
}

fn walk(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let relative = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
        if entry.path().is_dir() {
            walk(&entry.path(), &relative, out);
        } else {
            out.push((relative, entry.path()));
        }
    }
}

pub(in crate::space) fn module_file(path: &Path) -> io::Result<Vec<u8>> {
    fs::read(path)
}

pub(in crate::space) fn restore_file(target: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(target, bytes)
}

/// L’export d’un module, à l’endroit choisi par l’utilisateur.
pub(in crate::space) fn write_export(path: &Path, bytes: &[u8]) -> io::Result<()> {
    fs::write(path, bytes)
}

pub(in crate::space) fn export_text(path: &Path) -> io::Result<String> {
    fs::read_to_string(path)
}

/// Un fichier facultatif : absent, `None` ; illisible, l’erreur.
pub(in crate::space) fn text_if_present(path: &Path) -> io::Result<Option<String>> {
    crate::kernel::adapters::best_effort::read_if_exists(path)
}

/// Efface un dossier au mieux ; un échec est noté au journal.
pub(in crate::space) fn discard_folder(path: &Path) {
    crate::kernel::adapters::best_effort::remove_dir_all(path);
}
