//! La corbeille des agents sur le disque, et les déplacements de fiches et de carnets. Sans rien décider.

use std::path::{Path, PathBuf};

use crate::kernel::error::AppResult;

/// Les retraits gardés dans `bin` : leur dossier et le texte de leur liste `manifest`.
pub(in crate::agents) fn kept(bin: &Path, manifest: &str) -> Vec<(PathBuf, String)> {
    let Ok(found) = std::fs::read_dir(bin) else { return Vec::new() };
    found.flatten().filter_map(|entry| Some((entry.path(), std::fs::read_to_string(entry.path().join(manifest)).ok()?))).collect()
}

/// Efface un retrait périmé ; un échec sera repris au passage suivant.
pub(in crate::agents) fn erase_expired(kept: &Path) {
    let _ = std::fs::remove_dir_all(kept);
}

/// Efface un retrait rendu.
pub(in crate::agents) fn erase(kept: &Path) -> AppResult<()> {
    std::fs::remove_dir_all(kept)?;
    Ok(())
}

pub(in crate::agents) fn create(kept: &Path) -> AppResult<()> {
    std::fs::create_dir_all(kept)?;
    Ok(())
}

pub(in crate::agents) fn write_list(file: &Path, content: &str) -> AppResult<()> {
    std::fs::write(file, content)?;
    Ok(())
}

pub(in crate::agents) fn has_folder(dir: &Path) -> bool {
    dir.is_dir()
}

/// Déplace un dossier, aussi d’un disque à l’autre : copie entière avant d’effacer la source. Rien s’il n’existe pas.
pub(in crate::agents) fn move_folder(from: &Path, to: &Path) -> AppResult<()> {
    if !from.is_dir() {
        return Ok(());
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if to.exists() || std::fs::rename(from, to).is_err() {
        crate::platform::files::copy_dir(from, to)?;
        std::fs::remove_dir_all(from)?;
    }
    Ok(())
}

/// Copie le fichier puis efface la source.
pub(in crate::agents) fn move_file(from: &Path, to: &Path) -> AppResult<()> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::copy(from, to)?;
    std::fs::remove_file(from)?;
    Ok(())
}

/// Les fichiers de `dir`, sous-dossiers compris, en chemins relatifs à `root` avec `/`, triés.
pub(in crate::agents) fn files_under(root: &Path, dir: &Path, found: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            files_under(root, &path, found);
        } else if let Ok(relative) = path.strip_prefix(root) {
            found.push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
    found.sort();
}

pub(in crate::agents) fn is_taken(path: &Path) -> bool {
    path.exists()
}

pub(in crate::agents) fn is_file(path: &Path) -> bool {
    path.is_file()
}

pub(in crate::agents) fn same_content(one: &Path, other: &Path) -> bool {
    std::fs::read(one).ok() == std::fs::read(other).ok()
}
