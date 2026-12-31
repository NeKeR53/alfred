//! Gestes sur des fichiers et des dossiers, sans métier : écrire un JSON, copier un dossier, prendre son empreinte.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::kernel::error::AppResult;

pub fn write_json<T: Serialize>(path: &Path, value: &T) -> AppResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut text = serde_json::to_string_pretty(value)?;
    text.push('\n');
    // Un lien symbolique reste un lien : c’est le fichier qu’il désigne qui est remplacé.
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    crate::kernel::adapters::atomic::write(&target, text.as_bytes(), false)?;
    Ok(())
}

pub fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

pub fn code_fingerprint(dir: &Path) -> String {
    code_fingerprint_without(dir, &[])
}

/// Empreinte du code d’un module sans les fichiers `skipped` (chemins complets).
pub fn code_fingerprint_without(dir: &Path, skipped: &[PathBuf]) -> String {
    use std::hash::{Hash, Hasher};
    fn walk(dir: &Path, base: &Path, skipped: &[PathBuf], hasher: &mut std::collections::hash_map::DefaultHasher) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let path = entry.path();
            if skipped.contains(&path) {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            path.strip_prefix(base).unwrap_or(&path).hash(hasher);
            if meta.is_dir() {
                walk(&path, base, skipped, hasher);
                continue;
            }
            meta.len().hash(hasher);
            if let Ok(modified) = meta.modified() {
                modified.hash(hasher);
            }
        }
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    walk(dir, dir, skipped, &mut hasher);
    format!("{:016x}", hasher.finish())
}
