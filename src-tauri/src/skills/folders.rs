//! Le dossier d’un skill de `skills/` et son `SKILL.md`.

use crate::kernel::space::valid_id;
use crate::skills::adapters::skill_dirs;
use crate::skills::api::SKILLS_DIR;
use std::path::{Path, PathBuf};

pub(super) const SKILL_FILE: &str = "SKILL.md";

/// Dossier d’un skill de `skills/`, s’il existe (un `SKILL.md`, vrai fichier).
pub fn space_skill_dir(root: &Path, name: &str) -> Option<PathBuf> {
    let dir = root.join(SKILLS_DIR).join(name);
    (valid_id(name) && skill_dirs::own_card(&dir).is_some()).then_some(dir)
}
