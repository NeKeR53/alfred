//! Les noms de l’espace de travail que plusieurs modules lisent sans avoir besoin du reste (`space.rs`, `space_snapshots.rs`), et le dossier de l’utilisateur.

use std::path::PathBuf;

/// Données locales de l’espace (base SQLite) : jamais versionnées.
pub const LOCAL_DIR: &str = ".alfred";

/// Ce que `materialize` écrit dans l’espace, relatif à sa racine (`/` final : un dossier). Alfred le réécrit à chaque
/// ouverture : ce n’est le travail ni de l’utilisateur ni de l’agent, et les photos des tours ne le prennent pas.
pub const GENERATED: &[&str] = &["AGENTS.md", "CLAUDE.md", "docs/alfred/"];

pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}
