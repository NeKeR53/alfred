//! Le dépôt d’où part l’essai du droit d’écrire, et les envois à blanc.

use std::path::Path;
use std::time::Instant;

use crate::kernel::adapters::atomic;
use crate::kernel::error::AppResult;
use crate::platform::{git, git_network};

/// Le dossier est un dépôt qui a un commit.
pub(in crate::studio) fn ready(dir: &Path) -> bool {
    dir.join(".git").exists() && git::run(dir, &["rev-parse", "-q", "--verify", "HEAD"]).is_ok()
}

/// Refait un dépôt d’un seul commit vide.
pub(in crate::studio) fn rebuild(dir: &Path) -> AppResult<()> {
    atomic::remove_tree(dir)?;
    std::fs::create_dir_all(dir)?;
    git::init(dir)?;
    git::empty_commit(dir)
}

/// `git push --dry-run` vers `url` : rien n’est envoyé. `Err` : ce que git a écrit.
pub(in crate::studio) fn dry_push(dir: &Path, url: &str, target: &str, env: &[(&str, String)], deadline: Instant) -> Result<(), String> {
    let push = ["push", "--dry-run", "--quiet", "--no-verify", "--", url, target];
    match git_network::remote_git_until(dir, &push, env, Some(deadline)) {
        Ok(_) => Ok(()),
        Err(error) => Err(git_network::stderr_of(&error)),
    }
}

/// Git dit que le réseau ou le certificat a manqué.
pub(in crate::studio) fn network_failure(stderr: &str) -> bool {
    git_network::connection_failure(stderr) || git_network::certificate_failure(stderr)
}
