//! `alfred.lock.json` sur le disque de l’espace, et son commit.

use std::fs;
use std::io;
use std::path::Path;

use crate::kernel::error::AppResult;
use crate::kernel::adapters::kept_json::Kept;
use crate::kernel::space::LOCAL_DIR;
use crate::marketplace::module_lock::{Lock, LOCK_FILE};
use crate::platform::git;

/// Fichiers déjà lus, pour les lectures module par module ; relus dès qu’ils changent.
static LOCKS: Kept<Lock> = Kept::new();

pub(in crate::marketplace) fn forget() {
    LOCKS.forget();
}

pub(in crate::marketplace) fn cached(root: &Path, parse: fn(&str) -> AppResult<Lock>) -> AppResult<std::sync::Arc<Lock>> {
    LOCKS.read(&root.join(LOCK_FILE), parse)
}

pub(in crate::marketplace) fn present(root: &Path) -> bool {
    root.join(LOCK_FILE).exists()
}

/// Sûrement absent : un accès refusé n’est pas une absence.
pub(in crate::marketplace) fn surely_absent(root: &Path) -> bool {
    matches!(root.join(LOCK_FILE).try_exists(), Ok(false))
}

pub(in crate::marketplace) fn text(root: &Path) -> io::Result<String> {
    fs::read_to_string(root.join(LOCK_FILE))
}

/// Écrit le fichier d’un seul geste : un fichier temporaire (dans `.alfred/tmp`, hors git) puis un renommage. Un
/// arrêt au milieu laisse l’ancien fichier entier.
pub(in crate::marketplace) fn write(root: &Path, text: &str) -> io::Result<()> {
    let staging = root.join(LOCAL_DIR).join("tmp");
    fs::create_dir_all(&staging)?;
    let temporary = staging.join(crate::kernel::adapters::atomic::temporary_name(LOCK_FILE));
    crate::kernel::adapters::atomic::write_through(&temporary, &root.join(LOCK_FILE), text.as_bytes(), false)
}

pub(in crate::marketplace) fn commit(root: &Path, message: &str) -> AppResult<()> {
    git::commit_path(root, LOCK_FILE, message).map(|_| ())
}
