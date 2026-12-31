//! Ce que git sait de l’espace. `Err` : ce que git a répondu.

use std::path::Path;

use crate::platform::git;

pub(in crate::studio) fn status(root: &Path, prefix: &str) -> Result<String, String> {
    git::run(root, &["status", "--porcelain=v1", "--untracked-files=all", "--", prefix]).map_err(|error| error.message)
}

/// Le nom de la branche suivie ; `None` si git n’en donne pas.
pub(in crate::studio) fn upstream(root: &Path) -> Option<String> {
    git::run(root, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"]).ok()
}

/// Les commits pas encore poussés qui touchent `prefix`, chacun précédé de `\x1e`, avec leurs fichiers.
pub(in crate::studio) fn unpushed_log(root: &Path, prefix: &str) -> Result<String, String> {
    git::run(root, &["log", "--format=%x1e%H", "--name-only", "@{upstream}..HEAD", "--", prefix]).map_err(|error| error.message)
}
