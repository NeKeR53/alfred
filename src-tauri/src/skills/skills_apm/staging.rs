//! Le projet préparé à part : l’installer au verrou, y fixer un tag, puis le mettre à la place du projet.

use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use crate::skills::adapters::{apm_files, skill_dirs};
use crate::skills::adapters::apm_receipts::{pack_receipt, unpack_receipt};
use crate::skills::api::UpdatePolicies;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;
use super::manifest::{set_ref, text};
use super::packages::{Package, packages};
use super::places::{REPLACED, STAGE, project_dir, skills_root_of};
use super::policies::{package_policy, wanted_ref};
use super::program::{Run, failure, plain, run, space_home};

/// `apm install` complet, où les paquets autres que `moving` restent à la version du verrou. APM résout de nouveau un
/// paquet dont le verrou tient un tag exact et apm.yml une plage : sa référence du verrou reprend donc sa place dans
/// apm.yml le temps de l’installation.
pub(super) fn install_locked(state: &AppState, project: &Path, moving: Option<&str>) -> AppResult<Run> {
    let manifest = project.join("apm.yml");
    let held: Vec<Package> = packages(project)?
        .into_iter()
        .filter(|package| Some(package.key.as_str()) != moving && package.version.is_some() && package.reference != package.locked)
        .collect();
    for package in &held {
        set_ref(&manifest, &package.key, package.locked.as_deref())?;
    }
    let result = run(state, project, &["install", "--no-frozen"]);
    for package in &held {
        set_ref(&manifest, &package.key, package.reference.as_deref())?;
    }
    result
}

/// Un projet refait à part repose chaque skill depuis sa source. Ceux des autres paquets que `key` y reprennent leur
/// dossier du projet, avec ce que l’utilisateur a changé ou ajouté sur place.
pub(super) fn carry_skills(project: &Path, staged: &Path, key: &str) -> AppResult<()> {
    let own: BTreeSet<String> = packages(project)?
        .into_iter()
        .chain(packages(staged)?)
        .filter(|package| package.key == key)
        .flat_map(|package| package.skills)
        .collect();
    let (from, to) = (skills_root_of(project), skills_root_of(staged));
    if !skill_dirs::has_folder(&from) {
        return Ok(());
    }
    for (name, dir) in apm_files::folders(&from)? {
        if name.to_str().is_some_and(|name| own.contains(name)) {
            continue;
        }
        let target = to.join(name);
        apm_files::clear(&target)?;
        apm_files::copy_tree(&dir, &target)?;
    }
    Ok(())
}

/// Fixe le paquet dans le projet à part `staged`. Rend `false` s’il n’a pas de tag sémantique.
pub(super) fn pin_in(state: &AppState, space: &Space, staged: &Path, key: &str) -> AppResult<bool> {
    prepare(&project_dir(space), staged, Some(key))?;
    let manifest = staged.join("apm.yml");
    if !set_ref(&manifest, key, Some(">=0.0.0"))? {
        return Ok(false);
    }
    let latest = install_locked(state, staged, Some(key))?;
    let package = packages(staged)?.into_iter().find(|package| package.key == key);
    let Some(package) = package.filter(|package| latest.ok && package.version.is_some()) else {
        // Pas de tag sémantique : la branche par défaut, telle qu’installée. Une autre cause se lit dans le journal.
        log::info!("« {key} » reste sur sa branche : {}", plain(&latest.output));
        return Ok(false);
    };
    let reference = wanted_ref(&package, package_policy(&*state.port::<dyn UpdatePolicies>(), space, &package)).unwrap_or_default();
    set_ref(&manifest, key, Some(&reference))?;
    let pinned = install_locked(state, staged, Some(key))?;
    if !pinned.ok {
        return Err(failure(&format!("« {key} » : la version {} n’a pas pu être fixée", package.version.unwrap_or_default()), &pinned));
    }
    Ok(true)
}

/// Après l’installation d’un paquet : il vise son dernier tag sémantique, s’il en a, puis la plage que demande sa
/// politique (Bloquée : ce tag exact ; sinon `^<version>`). Sans tag, il reste sur la branche par défaut.
///
/// La version se résout dans un projet à part : dans le projet, APM refuse d’écraser les fichiers qu’il vient de poser
/// depuis la branche dès qu’ils diffèrent du tag (« conflicts with unmanaged file », APM 0.40.1). Un échec ne touche
/// donc pas au projet.
pub(super) fn pin_to_latest_tag(state: &AppState, space: &Space, key: &str) -> AppResult<()> {
    let staged = space.local_dir().join(STAGE);
    let pinned = pin_in(state, space, &staged, key).and_then(|pinned| {
        if !pinned {
            return Ok(());
        }
        carry_skills(&project_dir(space), &staged, key)?;
        // Une installation n’est pas une mise à jour : la version d’avant reste celle d’avant.
        swap_in(space, &staged, REPLACED)?;
        apm_files::discard(&space.local_dir().join(REPLACED));
        Ok(())
    });
    if skill_dirs::taken(&staged) {
        apm_files::discard(&staged);
    }
    pinned
}

/// Copie `apm.yml` et le verrou dans un projet neuf. `without` : paquet retiré du verrou, qu’APM résoudra de nouveau.
pub(super) fn prepare(project: &Path, target: &Path, without: Option<&str>) -> AppResult<()> {
    apm_files::clear(target)?;
    apm_files::folder(target)?;
    apm_files::copy(&project.join("apm.yml"), &target.join("apm.yml"))?;
    let lock = project.join("apm.lock.yaml");
    if let (Some(key), Ok(source)) = (without, apm_files::text(&lock)) {
        let mut value: serde_yaml_ng::Value =
            serde_yaml_ng::from_str(&source).map_err(|error| AppError::new(format!("Verrou d’APM illisible : {error}")))?;
        if let Some(list) = value.get_mut("dependencies").and_then(|deps| deps.as_sequence_mut()) {
            list.retain(|dependency| {
                let repo = text(dependency, "repo_url").unwrap_or_default();
                let full = match text(dependency, "virtual_path") {
                    Some(path) if !path.is_empty() => format!("{repo}/{path}"),
                    _ => repo,
                };
                full != key
            });
        }
        // Écrit en JSON, qui est aussi du YAML : APM le relit, puis réécrit son verrou.
        let json: Value = serde_yaml_ng::from_value(value).map_err(|error| AppError::new(error.to_string()))?;
        apm_files::write(&target.join("apm.lock.yaml"), serde_json::to_string_pretty(&json)?)?;
    } else if skill_dirs::has_file(&lock) {
        apm_files::copy(&lock, &target.join("apm.lock.yaml"))?;
    }
    Ok(())
}

/// Un reçu qui ne suit pas n’empêche pas l’échange : APM repart alors sans reçu.
pub(super) fn receipt_or_log(result: AppResult<()>) {
    if let Err(error) = result {
        log::warn!("reçu d’APM non suivi : {}", error.message);
    }
}

/// Le projet préparé devient le projet ; l’ancien est rangé dans `aside` (`PREVIOUS` : la version d’avant).
pub(super) fn swap_in(space: &Space, staged: &Path, aside: &str) -> AppResult<()> {
    let project = project_dir(space);
    let previous = space.local_dir().join(aside);
    let home = space_home(space);
    apm_files::clear(&previous)?;
    receipt_or_log(pack_receipt(&home, &project));
    receipt_or_log(pack_receipt(&home, staged));
    let swapped = apm_files::rename(&project, &previous).and_then(|()| {
        apm_files::rename(staged, &project).inspect_err(|_| {
            if let Err(undo) = apm_files::rename(&previous, &project) {
                log::error!("projet APM non remis en place : il est dans {} ({undo})", previous.display());
            }
        })
    });
    // Échange fait ou défait : le dossier en place retrouve son reçu.
    receipt_or_log(unpack_receipt(&home, &project));
    Ok(swapped?)
}
