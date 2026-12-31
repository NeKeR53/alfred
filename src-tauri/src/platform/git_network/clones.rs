//! Un clone jetable d’un dépôt distant : le faire, le mettre à jour, le réaligner, y commiter. Il n’est jamais modifié à
//! la main.

use std::fs;
use std::path::Path;

use super::{explain_remote, remote_git, stderr_of};
use crate::kernel::adapters::atomic::{remove_tree, remove_tree_or_log, rename_dir};
use crate::kernel::error::{AppError, AppResult};
use crate::{platform::git, platform::git_network};

/// Clone dans un dossier voisin puis le renomme : un clone interrompu ne laisse jamais un marketplace à moitié là.
pub(crate) fn clone_into(url: &str, target: &Path) -> AppResult<()> {
    let parent = target.parent().ok_or_else(|| AppError::new("Dossier des sources invalide."))?;
    fs::create_dir_all(parent)?;
    let staging_name = format!(".clone-{}", uuid::Uuid::new_v4().simple());
    let staging = parent.join(&staging_name);
    if let Err(error) = remote_git(parent, &["clone", "--quiet", "--", url, &staging_name]) {
        remove_tree_or_log(&staging);
        return Err(explain_remote(error, "clonage"));
    }
    rename_dir(&staging, target)?;
    Ok(())
}

fn remote_ref_exists(clone: &Path, name: &str) -> bool {
    git::run(clone, &["rev-parse", "-q", "--verify", &format!("refs/remotes/origin/{name}^{{commit}}")]).is_ok()
}

/// Âge à partir duquel un verrou de git est tenu pour orphelin : celui d’un git tué en cours de route.
const STALE_LOCK: std::time::Duration = std::time::Duration::from_secs(120);

/// Répare ce qu’un git interrompu laisse dans un clone, d’après son message d’erreur : verrou orphelin (du clone
/// seulement) et `origin/HEAD` cassée. Rend vrai si quelque chose a été réparé et qu’il faut réessayer.
fn repair_clone(clone: &Path, stderr: &str) -> bool {
    let mut repaired = false;
    let git_dir = clone.join(".git").canonicalize().ok();
    for lock in git_network::locks_in(stderr) {
        let inside = lock.canonicalize().ok().zip(git_dir.as_ref()).is_some_and(|(lock, dir)| lock.starts_with(dir));
        let old = fs::metadata(&lock)
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age >= STALE_LOCK);
        if inside && old && fs::remove_file(&lock).is_ok() {
            log::warn!("verrou git orphelin retiré : {}", lock.display());
            repaired = true;
        }
    }
    if stderr.to_lowercase().contains("refs/remotes/origin/head") {
        repaired |= git::run(clone, &["update-ref", "-d", "--no-deref", "refs/remotes/origin/HEAD"]).is_ok()
            || fs::remove_file(clone.join(".git").join("refs").join("remotes").join("origin").join("HEAD")).is_ok();
    }
    repaired
}

pub(crate) fn fetch_and_align(clone: &Path) -> AppResult<()> {
    fetch(clone)?;
    align_repaired(clone)
}

/// Récupère le distant (réseau) ; les fichiers du clone ne changent pas.
pub(crate) fn fetch(clone: &Path) -> AppResult<()> {
    let fetch = ["fetch", "--prune", "--quiet", "origin"];
    let fetched = match remote_git(clone, &fetch) {
        Err(error) if repair_clone(clone, &stderr_of(&error)) => remote_git(clone, &fetch),
        other => other,
    };
    fetched.map_err(|error| explain_remote(error, "rafraîchissement"))?;
    if !remote_ref_exists(clone, "HEAD") {
        // Dépôt cloné vide puis alimenté, ou branche par défaut supprimée : on redemande au distant laquelle suivre.
        let _ = remote_git(clone, &["remote", "set-head", "origin", "--auto"]);
    }
    Ok(())
}

pub(crate) fn align_repaired(clone: &Path) -> AppResult<()> {
    match align(clone) {
        Err(error) if repair_clone(clone, &stderr_of(&error)) => align(clone),
        other => other,
    }
}

/// Branche du distant que le clone suit : sa branche par défaut, sinon celle du clone si le distant l’a, sinon la
/// première qu’il propose. `None` tant que le distant n’a aucun commit.
pub(crate) fn remote_branch(clone: &Path) -> Option<String> {
    if remote_ref_exists(clone, "HEAD") {
        let target = git::run(clone, &["symbolic-ref", "-q", "refs/remotes/origin/HEAD"]).unwrap_or_default();
        if let Some(branch) = target.strip_prefix("refs/remotes/origin/") {
            return Some(branch.to_string());
        }
    }
    if let Ok(current) = git::run(clone, &["symbolic-ref", "-q", "--short", "HEAD"]) {
        if remote_ref_exists(clone, &current) {
            return Some(current);
        }
    }
    git::run(clone, &["for-each-ref", "--format=%(refname)", "refs/remotes/origin"])
        .ok()?
        .lines()
        .filter_map(|reference| reference.strip_prefix("refs/remotes/origin/"))
        .find(|branch| *branch != "HEAD")
        .map(str::to_string)
}

/// Remet le clone exactement dans l’état du distant tel qu’il a été récupéré. Le clone n’est jamais modifié à la
/// main : tout ce qui s’y trouve en plus est le reste d’une publication qui n’a pas abouti.
pub(crate) fn align(clone: &Path) -> AppResult<()> {
    match remote_branch(clone) {
        Some(branch) => {
            git::run(clone, &["checkout", "-q", "-f", "-B", &branch, &format!("refs/remotes/origin/{branch}")])?;
            git::run(clone, &["clean", "-fdxq"])?;
        }
        None => {
            // Distant sans commit : rien à suivre, donc rien ne doit rester non plus dans le clone.
            if git::run(clone, &["rev-parse", "-q", "--verify", "HEAD"]).is_ok() {
                git::run(clone, &["update-ref", "-d", "HEAD"])?;
            }
            let _ = git::run(clone, &["read-tree", "--empty"]);
            for entry in fs::read_dir(clone)?.flatten() {
                if entry.file_name() != ".git" {
                    remove_tree(&entry.path())?;
                }
            }
        }
    }
    Ok(())
}

/// Commit dans le clone d’un marketplace, sous l’identité git de l’utilisateur pour que l’équipe voie qui a
/// publié ; sous celle d’Alfred si le poste n’en a pas. La signature est désactivée : elle pourrait demander une
/// phrase secrète.
pub(crate) fn commit_clone(clone: &Path, message: &str) -> AppResult<Option<String>> {
    git::run(clone, &["add", "-A"])?;
    if !git::has_changes(clone)? {
        return Ok(None);
    }
    let mut args = git::user_identity_args(clone);
    args.extend(["commit", "-q", "--no-verify", "-m", message]);
    git::run(clone, &args)?;
    git::run(clone, &["rev-parse", "HEAD"]).map(Some)
}
