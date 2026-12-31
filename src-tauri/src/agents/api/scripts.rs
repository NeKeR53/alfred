//! Où sont la fiche d’un agent, son carnet et ses scripts gardés dans l’espace : des chemins, sans lecture du disque.

use std::path::PathBuf;

use crate::kernel::space::{Space, LOCAL_DIR};

/// Dossier des fiches dans l’espace.
pub const DIR: &str = "agents";

pub fn agent_dir(space: &Space, id: &str) -> PathBuf {
    space.root.join(DIR).join(id)
}

pub fn notebook_dir(space: &Space, agent: &str) -> PathBuf {
    space.root.join(LOCAL_DIR).join(DIR).join(agent).join("carnet")
}
