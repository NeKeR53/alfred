//! Les dossiers du projet APM de l’espace et de ses skills.

use crate::kernel::space::{Space, valid_id};
use crate::skills::adapters::{apm_files, skill_dirs};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Dossiers de `.alfred/` : le projet APM, le projet où se prépare une mise à jour, la version d’avant.
const PROJECT: &str = "apm";

pub(super) const STAGE: &str = "apm-stage";

pub(super) const PREVIOUS: &str = "apm-previous";

/// Le projet remplacé par une installation, le temps de l’échange : ce n’est pas une version d’avant.
pub(super) const REPLACED: &str = "apm-replaced";

pub use crate::skills::api::apm_skills_root as skills_root;

pub fn project_dir(space: &Space) -> PathBuf {
    space.local_dir().join(PROJECT)
}

/// Dossier d’un skill APM de l’espace, s’il existe.
pub fn skill_dir(root: &Path, name: &str) -> Option<PathBuf> {
    let dir = skills_root(root).join(name);
    (valid_id(name) && skill_dirs::own_card(&dir).is_some()).then_some(dir)
}

pub(super) fn installed_names(space: &Space) -> BTreeSet<String> {
    apm_files::names(&skills_root(&space.root)).into_iter().filter(|name| skill_dir(&space.root, name).is_some()).collect()
}

pub(super) fn skills_root_of(project: &Path) -> PathBuf {
    project.join(".agents").join("skills")
}
