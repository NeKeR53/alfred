//! Les dossiers des tâches déléguées et leurs livrables sur le disque, sans rien décider.

use std::path::{Path, PathBuf};

pub(in crate::agents) fn is_folder(path: &Path) -> bool {
    path.is_dir()
}

/// Le chemin réel, liens symboliques suivis.
pub(in crate::agents) fn real_path(path: &Path) -> std::io::Result<PathBuf> {
    path.canonicalize()
}

pub(in crate::agents) fn is_there(path: &Path) -> bool {
    path.exists()
}
