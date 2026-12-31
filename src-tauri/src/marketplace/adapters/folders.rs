//! Ce qu’un dossier du poste est : un espace de travail, un dépôt nu, un endroit sous un autre.

use std::fs;
use std::path::{Path, PathBuf};

use crate::kernel::space::SPACE_FILE;

/// `path` est-il sous `dir`, liens résolus ?
pub(in crate::marketplace) fn lies_within(path: &Path, dir: &Path) -> bool {
    let canonical = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    canonical(path).starts_with(canonical(dir))
}

pub(in crate::marketplace) fn holds_workspace(path: &Path) -> bool {
    path.join(SPACE_FILE).exists()
}

pub(in crate::marketplace) fn is_bare_repository(path: &Path) -> bool {
    !path.join(".git").exists() && path.join("HEAD").is_file() && path.join("objects").is_dir() && path.join("refs").is_dir()
}

pub(in crate::marketplace) fn real_path(path: &Path) -> Option<PathBuf> {
    path.canonicalize().ok()
}
