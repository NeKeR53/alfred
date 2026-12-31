//! Le dépôt d’équipe d’un module : son clone sur le disque et git.

use std::path::{Path, PathBuf};

use crate::kernel::adapters::atomic::remove_tree;
use crate::kernel::error::{AppError, AppResult};
use crate::platform::{git, git_network};

/// Les fichiers JSON d’un dossier du clone et leur texte. Un dossier absent n’en a aucun.
pub(in crate::functions) fn json_files(dir: &Path) -> AppResult<Vec<(PathBuf, String)>> {
    let mut found = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(found),
        Err(error) => return Err(error.into()),
    };
    for entry in entries {
        let path = entry?.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let text = std::fs::read_to_string(&path)?;
        found.push((path, text));
    }
    Ok(found)
}

pub(in crate::functions) fn write_file(dir: &Path, file: &Path, text: &str) -> AppResult<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(file, text)?;
    Ok(())
}

/// Retire un fichier ; déjà absent, rien à faire.
pub(in crate::functions) fn remove_file(file: &Path) -> std::io::Result<()> {
    crate::kernel::adapters::best_effort::missing_ok(std::fs::remove_file(file))
}

pub(in crate::functions) fn is_cloned(clone: &Path) -> bool {
    clone.join(".git").exists()
}

/// Un clone neuf : ce qui restait du précédent est retiré.
pub(in crate::functions) fn clone_afresh(url: &str, clone: &Path) -> AppResult<()> {
    remove_tree(clone)?;
    git_network::clone_into(url, clone)
}

pub(in crate::functions) fn fetch_and_align(clone: &Path) -> AppResult<()> {
    git_network::fetch_and_align(clone)
}

/// `None` : rien à envoyer.
pub(in crate::functions) fn commit(clone: &Path, message: &str) -> AppResult<Option<String>> {
    git_network::commit_clone(clone, message)
}

/// La branche du dépôt distant, sinon celle du clone.
pub(in crate::functions) fn branch(clone: &Path) -> Option<String> {
    git_network::remote_branch(clone).or_else(|| git::run(clone, &["symbolic-ref", "-q", "--short", "HEAD"]).ok())
}

pub(in crate::functions) fn push(clone: &Path, branch: &str) -> AppResult<()> {
    git_network::remote_git(clone, &["push", "--quiet", "origin", &format!("HEAD:refs/heads/{branch}")]).map(drop)
}

/// L’envoi a été refusé parce que le dépôt a avancé entre-temps.
pub(in crate::functions) fn moved_on(error: &AppError) -> bool {
    git_network::remote_advanced(error)
}

/// L’erreur de git, dite avec ce qu’Alfred faisait.
pub(in crate::functions) fn explained(error: AppError, action: &str) -> AppError {
    git_network::explain_remote(error, action)
}

/// Retire la copie du dépôt d’un module ; un échec est journalisé.
pub(in crate::functions) fn discard_clone(dir: &Path) {
    crate::kernel::adapters::atomic::remove_tree_or_log(dir);
}
