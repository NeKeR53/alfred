//! La version d’avant de chaque module (`.alfred/module-previous/`, hors git) : un dossier et son origine.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::kernel::space::Space;

const ORIGIN: &str = ".origin.json";

pub(in crate::marketplace) fn dir(space: &Space, module_id: &str) -> PathBuf {
    space.local_dir().join("module-previous").join(module_id)
}

fn origin_file(space: &Space, module_id: &str) -> PathBuf {
    space.local_dir().join("module-previous").join(format!("{module_id}.origin.json"))
}

/// Dossier où préparer la prochaine version d’avant (`<id>.next`).
pub(in crate::marketplace) fn next_dir(space: &Space, module_id: &str) -> PathBuf {
    space.local_dir().join("module-previous").join(format!("{module_id}.next"))
}

/// Note l’origine dans le dossier préparé.
pub(in crate::marketplace) fn note_origin(next: &Path, origin: &str) -> io::Result<()> {
    fs::write(next.join(ORIGIN), origin)
}

/// L’origine notée dans le dossier préparé devient celle de la version d’avant.
pub(in crate::marketplace) fn keep_origin(space: &Space, module_id: &str, next: &Path) -> io::Result<()> {
    fs::rename(next.join(ORIGIN), origin_file(space, module_id))
}

pub(in crate::marketplace) fn origin(space: &Space, module_id: &str) -> Option<String> {
    fs::read_to_string(origin_file(space, module_id)).ok()
}

pub(in crate::marketplace) fn forget_origin(space: &Space, module_id: &str) {
    crate::kernel::adapters::best_effort::remove_file(&origin_file(space, module_id));
}
