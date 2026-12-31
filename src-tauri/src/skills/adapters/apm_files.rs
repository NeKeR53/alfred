//! Les fichiers d’APM : son projet dans l’espace, ses catalogues, et ce qu’Alfred note à côté.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::kernel::error::AppResult;

pub(in crate::skills) fn text(file: &Path) -> std::io::Result<String> {
    fs::read_to_string(file)
}

pub(in crate::skills) fn write(file: &Path, content: impl AsRef<[u8]>) -> std::io::Result<()> {
    fs::write(file, content)
}

pub(in crate::skills) fn folder(dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dir)
}

pub(in crate::skills) fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::copy(from, to).map(|_| ())
}

pub(in crate::skills) fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    crate::platform::files::copy_dir(from, to)
}

pub(in crate::skills) fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::rename(from, to)
}

/// Retire un fichier ; déjà absent, c’est fait.
pub(in crate::skills) fn remove_file(file: &Path) -> std::io::Result<()> {
    crate::kernel::adapters::best_effort::missing_ok(fs::remove_file(file))
}

/// Retire ce dossier s’il est là.
pub(in crate::skills) fn clear(dir: &Path) -> std::io::Result<()> {
    if dir.exists() {
        fs::remove_dir_all(dir)?;
    }
    Ok(())
}

/// Jette un dossier de travail : s’il résiste, c’est noté, sans échec.
pub(in crate::skills) fn discard(dir: &Path) {
    crate::kernel::adapters::best_effort::remove_dir_all(dir);
}

/// Les sous-dossiers d’un dossier : (nom, chemin), liens symboliques écartés.
pub(in crate::skills) fn folders(dir: &Path) -> AppResult<Vec<(OsString, PathBuf)>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            found.push((entry.file_name(), entry.path()));
        }
    }
    Ok(found)
}

/// Les noms des entrées d’un dossier ; aucun s’il est illisible.
pub(in crate::skills) fn names(dir: &Path) -> Vec<String> {
    fs::read_dir(dir).map(|entries| entries.flatten().filter_map(|entry| entry.file_name().to_str().map(str::to_string)).collect()).unwrap_or_default()
}

/// Les fiches JSON du cache des marketplaces, lues une à une.
pub(in crate::skills) fn catalogs(home: &Path) -> impl Iterator<Item = String> {
    fs::read_dir(home.join("cache").join("marketplace")).into_iter().flatten().flatten().filter_map(|entry| {
        let file = entry.file_name().to_string_lossy().to_string();
        if !file.ends_with(".json") || file.ends_with(".meta.json") {
            return None;
        }
        fs::read_to_string(entry.path()).ok()
    })
}

/// Fichiers d’un dossier (chemins relatifs en `/` → empreinte).
pub(in crate::skills) fn tree(dir: &Path) -> BTreeMap<String, String> {
    fn walk(base: &Path, dir: &Path, found: &mut BTreeMap<String, String>) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                walk(base, &path, found);
            } else if kind.is_file() {
                let relative = path.strip_prefix(base).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                found.insert(relative, hash(&path).unwrap_or_default());
            }
        }
    }
    let mut found = BTreeMap::new();
    walk(dir, dir, &mut found);
    found
}

/// Empreinte d’un fichier, comme le verrou d’APM l’écrit.
pub(in crate::skills) fn hash(file: &Path) -> Option<String> {
    let bytes = fs::read(file).ok()?;
    Some(format!("sha256:{:x}", Sha256::digest(&bytes)))
}
