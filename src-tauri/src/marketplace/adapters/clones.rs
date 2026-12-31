//! Git sur les clones des sources : les créer, les aligner sur le distant, y lire et y publier.

use std::path::Path;

use crate::kernel::error::{AppError, AppResult};
use crate::marketplace::api::{Files, SKIPPED};
use crate::platform::{git, git_network};

pub(in crate::marketplace) fn present(clone: &Path) -> bool {
    clone.join(".git").exists()
}

pub(in crate::marketplace) fn create(url: &str, target: &Path) -> AppResult<()> {
    git_network::clone_into(url, target)
}

/// Demande au distant ce qu’il a de neuf, sans toucher aux fichiers du clone.
pub(in crate::marketplace) fn fetch(clone: &Path) -> AppResult<()> {
    git_network::fetch(clone)
}

/// Aligne le clone sur ce qui vient d’être reçu, en levant les verrous abandonnés.
pub(in crate::marketplace) fn align_repaired(clone: &Path) -> AppResult<()> {
    git_network::align_repaired(clone)
}

pub(in crate::marketplace) fn align(clone: &Path) -> AppResult<()> {
    git_network::align(clone)
}

pub(in crate::marketplace) fn fetch_and_align(clone: &Path) -> AppResult<()> {
    git_network::fetch_and_align(clone)
}

/// Sortie de git d’un échec.
pub(in crate::marketplace) fn output_of(error: &AppError) -> String {
    git_network::stderr_of(error)
}

/// La même, sans identifiants, pour être montrée.
pub(in crate::marketplace) fn shown_output_of(error: &AppError) -> String {
    git_network::redact(&git_network::stderr_of(error))
}

/// L’échec vient-il du réseau ou du serveur, et non du clone ?
pub(in crate::marketplace) fn remote_is_failing(error: &AppError) -> bool {
    git_network::remote_failure(&git_network::stderr_of(error))
}

/// Le distant a-t-il refusé l’envoi parce qu’il a avancé ?
pub(in crate::marketplace) fn remote_has_advanced(error: &AppError) -> bool {
    git_network::remote_advanced(error)
}

pub(in crate::marketplace) fn explain(error: AppError, action: &str) -> AppError {
    git_network::explain_remote(error, action)
}

/// Dernier commit du clone qui touche le dossier du module.
pub(in crate::marketplace) fn last_commit(clone: &Path, module: &str) -> String {
    git::run(clone, &["log", "-1", "--format=%H", "--", module]).unwrap_or_default()
}

/// Commite tout ce que le clone a de changé ; `None` s’il n’y a rien.
pub(in crate::marketplace) fn commit(clone: &Path, message: &str) -> AppResult<Option<String>> {
    git_network::commit_clone(clone, message)
}

/// Envoie le commit courant sur la branche par défaut du distant.
pub(in crate::marketplace) fn push(clone: &Path) -> AppResult<()> {
    let branch = git_network::remote_branch(clone)
        .or_else(|| git::run(clone, &["symbolic-ref", "-q", "--short", "HEAD"]).ok())
        .unwrap_or_else(|| "main".to_string());
    git_network::remote_git(clone, &["push", "--quiet", "origin", &format!("HEAD:refs/heads/{branch}")]).map(|_| ())
}

/// Contenu du dossier `module` à `commit`, lu dans le clone ; `None` si ce commit n’y est pas (ou plus). Les liens
/// symboliques et `SKIPPED` sont laissés de côté, comme à la copie.
pub(in crate::marketplace) fn tree_files(clone: &Path, commit: &str, module: &str) -> Option<Files> {
    if commit.is_empty() || !present(clone) {
        return None;
    }
    git::run(clone, &["cat-file", "-e", &format!("{commit}^{{commit}}")]).ok()?;
    let prefix = format!("{module}/");
    let listing = git::run(clone, &["ls-tree", "-r", "-z", commit, "--", &prefix]).ok()?;
    let mut entries: Vec<(String, String)> = Vec::new();
    for record in listing.split('\0').filter(|record| !record.is_empty()) {
        let (meta, path) = record.split_once('\t')?;
        let mut fields = meta.split_whitespace();
        let (mode, kind, object) = (fields.next()?, fields.next()?, fields.next()?);
        if kind != "blob" || mode == "120000" {
            continue;
        }
        let Some(relative) = path.strip_prefix(&prefix) else { continue };
        if relative.split('/').any(|part| SKIPPED.contains(&part)) {
            continue;
        }
        entries.push((relative.to_string(), object.to_string()));
    }
    if entries.is_empty() {
        return None;
    }
    let input: String = entries.iter().map(|(_, object)| format!("{object}\n")).collect();
    let output = git::run_with_input(clone, &["cat-file", "--batch"], input.as_bytes()).ok()?;
    let mut files = Files::new();
    let mut at = 0;
    for (path, _) in entries {
        let end = at + output[at..].iter().position(|byte| *byte == b'\n')?;
        let header = String::from_utf8_lossy(&output[at..end]).to_string();
        let size: usize = header.rsplit(' ').next()?.parse().ok()?;
        let start = end + 1;
        files.insert(path, output.get(start..start + size)?.to_vec());
        at = start + size + 1;
    }
    Some(files)
}
