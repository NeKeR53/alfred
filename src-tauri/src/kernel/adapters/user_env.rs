//! Ce que le système dit de l’utilisateur par son environnement.

use std::path::PathBuf;

pub(in crate::kernel) fn home_dir() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}
