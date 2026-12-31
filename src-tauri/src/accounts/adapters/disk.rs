//! Le disque des dossiers accordés : lire, écrire, déplacer, surveiller. Les chemins reçus sont déjà confinés.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::SystemTime;

/// Ce que le disque dit d’une entrée.
pub(in crate::accounts) struct Stat {
    pub link: bool,
    pub dir: bool,
    pub file: bool,
    pub len: u64,
    pub modified: Option<SystemTime>,
}

fn stat_of(meta: std::fs::Metadata) -> Stat {
    Stat {
        link: meta.file_type().is_symlink(),
        dir: meta.is_dir(),
        file: meta.is_file(),
        len: meta.len(),
        modified: meta.modified().ok(),
    }
}

/// L’entrée elle-même : un lien symbolique n’est pas suivi.
pub(in crate::accounts) fn entry(path: &Path) -> Option<Stat> {
    std::fs::symlink_metadata(path).ok().map(stat_of)
}

/// Ce que désigne le chemin, liens suivis.
pub(in crate::accounts) fn target(path: &Path) -> Option<Stat> {
    std::fs::metadata(path).ok().map(stat_of)
}

pub(in crate::accounts) fn is_folder(path: &Path) -> bool {
    path.is_dir()
}

/// Chemin réel (liens résolus) ; `None` si rien n’existe là.
pub(in crate::accounts) fn real_path(path: &Path) -> Option<PathBuf> {
    path.canonicalize().ok()
}

/// Le chemin réel, avec l’erreur du système.
pub(in crate::accounts) fn resolved(path: &Path) -> std::io::Result<PathBuf> {
    path.canonicalize()
}

/// Les sous-dossiers directs, avec leur nom (un lien vers un dossier n’en est pas un).
pub(in crate::accounts) fn subfolders(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    read.flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| (entry.file_name().to_string_lossy().to_string(), entry.path()))
        .collect()
}

/// Retire un dossier entier ; un échec est noté au journal.
pub(in crate::accounts) fn remove_tree(path: &Path) {
    crate::kernel::adapters::atomic::remove_tree_or_log(path);
}

pub(in crate::accounts) fn rename(source: &Path, target: &Path) -> std::io::Result<()> {
    std::fs::rename(source, target)
}

/// Les entrées directes d’un dossier ; aucune s’il ne se lit pas.
pub(in crate::accounts) fn children(dir: &Path) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    read.flatten().map(|item| item.path()).collect()
}

pub(in crate::accounts) fn content(path: &Path) -> std::io::Result<Vec<u8>> {
    std::fs::read(path)
}

/// Écrit d’un seul geste (fichier voisin puis renommage), dossiers parents créés.
pub(in crate::accounts) fn replace(path: &Path, parent: &Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(parent)?;
    crate::kernel::adapters::atomic::write(path, bytes, false)
}

pub(in crate::accounts) fn create_folders(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)
}

/// Envoie à la corbeille du système (supprimé directement dans les essais) ; l’erreur est celle du système.
pub(in crate::accounts) fn discard(path: &Path) -> Result<(), String> {
    #[cfg(test)]
    {
        let removed = if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
        removed.map_err(|error| error.to_string())
    }
    #[cfg(not(test))]
    trash::delete(path).map_err(|error| error.to_string())
}

/// Renomme ou déplace, dossiers parents créés ; réessaie tant que Windows tient le fichier.
pub(in crate::accounts) fn relocate(source: &Path, target: &Path) -> std::io::Result<()> {
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    crate::kernel::adapters::atomic::retrying(crate::kernel::adapters::atomic::held_by_windows, || std::fs::rename(source, target))
}

/// Une surveillance : elle s’arrête quand elle est abandonnée.
pub(in crate::accounts) struct Watcher(#[allow(dead_code)] notify::RecommendedWatcher);

/// Envoie chaque chemin changé sous `root` (les simples lectures sont tues).
pub(in crate::accounts) fn watch_tree(root: &Path, changed: Sender<PathBuf>) -> notify::Result<Watcher> {
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let Ok(event) = event else { return };
        if matches!(event.kind, notify::EventKind::Access(_)) {
            return;
        }
        for path in event.paths {
            let _ = changed.send(path);
        }
    })?;
    notify::Watcher::watch(&mut watcher, root, notify::RecursiveMode::Recursive)?;
    Ok(Watcher(watcher))
}
