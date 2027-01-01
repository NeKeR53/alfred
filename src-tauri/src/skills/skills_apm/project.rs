//! Installer et retirer les skills du projet APM de l’espace.

use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space::{Space, valid_id};
use crate::kernel::state::AppState;
use crate::skills::adapters::apm_receipts::valid_receipt;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use super::manifest::{drop_skill, ensure_project};
use super::packages::{package_of, packages};
use super::places::{installed_names, project_dir};
use super::program::{failure, run, space_home};
use super::queue::exclusive;
use super::staging::{install_locked, pin_to_latest_tag, receipt_or_log};

/// Source donnée par l’utilisateur : `plugin@marketplace`, `owner/repo`, `owner/repo/sous/dossier`, une adresse git.
/// Jamais une option d’APM ni un espace.
pub(super) fn checked_source(source: &str) -> AppResult<String> {
    let source = source.trim().trim_end_matches('/');
    let source = source.strip_prefix("https://github.com/").unwrap_or(source);
    let source = source.strip_suffix(".git").unwrap_or(source);
    let source = source.replace("/tree/main/", "/").replace("/tree/master/", "/");
    let allowed = |c: char| c.is_ascii_alphanumeric() || "-_./@:#~+".contains(c);
    if source.is_empty() || source.starts_with('-') || !source.chars().all(allowed) || source.contains("..") {
        return Err(AppError::new(
            "Source inconnue. Exemples : « document-skills@anthropic-agent-skills », « anthropics/skills », « anthropics/skills/skills/pdf », ou l’adresse https du dépôt.",
        ));
    }
    Ok(source)
}

pub(super) fn checked_skill(name: &str) -> AppResult<&str> {
    if valid_id(name) {
        Ok(name)
    } else {
        Err(AppError::new(format!("Nom de skill invalide : « {name} ».")))
    }
}

/// Installe des skills : `apm install <source> [--skill <nom>]…`. Les skills arrivent inactifs. Rend les skills
/// nouveaux, et ceux que masque un skill de `skills/` du même nom.
pub(super) fn install(state: &AppState, space: &Space, source: &str, skills: &[String]) -> AppResult<Value> {
    let source = checked_source(source)?;
    let dir = project_dir(space);
    ensure_project(&dir)?;
    receipt_or_log(valid_receipt(&space_home(space), &dir).map(|_| ()));
    let before: BTreeSet<String> = installed_names(space);
    let packages_before: BTreeSet<String> = packages(&dir)?.into_iter().map(|package| package.key).collect();
    let mut args = vec!["install", source.as_str()];
    for skill in skills {
        args.extend(["--skill", checked_skill(skill)?]);
    }
    let result = run(state, &dir, &args)?;
    if !result.ok {
        let error = failure(&format!("Installation de « {source} » impossible"), &result);
        crate::skills::notices::journal(state, "skills", &format!("apm/{source}"), false, None, &error.message, None);
        return Err(error);
    }
    let new_packages: Vec<String> = packages(&dir)?
        .into_iter()
        .map(|package| package.key)
        .filter(|key| !packages_before.contains(key))
        .collect();
    for key in &new_packages {
        if let Err(error) = pin_to_latest_tag(state, space, key) {
            log::warn!("{}", error.message);
        }
    }
    let added: Vec<String> = installed_names(space).difference(&before).cloned().collect();
    let hidden: Vec<String> =
        added.iter().filter(|name| crate::skills::folders::space_skill_dir(&space.root, name).is_some()).cloned().collect();
    let summary = if added.is_empty() {
        format!("« {source} » : déjà installé, rien de nouveau")
    } else {
        format!("« {source} » installé : {}", added.join(", "))
    };
    crate::skills::notices::journal(state, "skills", &format!("apm/{source}"), true, None, &summary, Some(&json!({ "skills": added })));
    Ok(json!({ "skills": added, "hidden": hidden, "scan": "ok", "output": result.output }))
}

/// Retire un skill APM : le paquet entier s’il n’a que lui (`apm uninstall`), sinon le skill seul de la liste
/// `skills` du paquet dans `apm.yml`, puis `apm install`, qui efface ses fichiers.
pub fn remove(state: &AppState, space: &Space, name: &str) -> AppResult<()> {
    let _work = exclusive();
    let package = package_of(space, name).ok_or_else(|| AppError::new(format!("Le skill « {name} » ne vient pas d’APM.")))?;
    let dir = project_dir(space);
    receipt_or_log(valid_receipt(&space_home(space), &dir).map(|_| ()));
    let result = if package.skills.len() <= 1 {
        run(state, &dir, &["uninstall", &package.key])?
    } else {
        drop_skill(&dir.join("apm.yml"), &package.key, name)?;
        install_locked(state, &dir, None)?
    };
    if !result.ok {
        return Err(failure(&format!("Retrait de « {name} » impossible"), &result));
    }
    crate::skills::notices::journal(state, "skills", &format!("apm/{}", package.key), true, None, &format!("Skill « {name} » retiré"), None);
    Ok(())
}
