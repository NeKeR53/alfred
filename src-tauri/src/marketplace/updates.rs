//! Mettre à jour les modules installés : ce qui est disponible, et l’appliquer.

use super::adapters::{clones, module_files, previous_store};
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;
use serde::Deserialize;
use serde_json::Value;
use serde_json::json;
use crate::kernel::error::AppError;
use crate::kernel::error::AppResult;
use crate::space::api::ModuleManifest;
use crate::kernel::space::Origin;
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use crate::marketplace::update_policy;
use super::catalog::{accesses, changes};
use super::manifests::{catalog_manifest, display_name};
use super::dependencies::{DependencyStep, breaking_dependents, broken_message, dependency_plan, steps_summary};
use super::install::{imported_origin, installed_module};
use super::local_changes::{changed_files_since, locally_modified};
use super::placement::{Placement, journal, replace_modules};
use super::previous::{keep_previous, promote_previous};
use super::sources::{Marketplace, clone_dir, fresh, load, refresh, same_url};
use super::versions::{check_seen, is_major_step, is_newer, notes_since};

/// Où en est la source d’un module installé.
pub(super) enum Source {
    /// Son marketplace n’est plus branché, ou son clone a disparu.
    Unplugged,
    /// Le marketplace est là, mais ne propose plus ce module.
    Withdrawn(Marketplace),
    Present { marketplace: Marketplace, dir: PathBuf, manifest: Box<ModuleManifest> },
}

pub(super) fn source_of(state: &AppState, marketplaces: &[Marketplace], module_id: &str, origin: &Origin) -> Source {
    let Some(marketplace) = marketplaces.iter().find(|marketplace| same_url(&marketplace.url, &origin.marketplace))
    else {
        return Source::Unplugged;
    };
    let clone = clone_dir(state, &marketplace.id);
    if !clones::present(&clone) {
        return Source::Unplugged;
    }
    match catalog_manifest(&clone, module_id) {
        Ok(manifest) => {
            Source::Present { marketplace: marketplace.clone(), dir: clone.join(module_id), manifest: Box::new(manifest) }
        }
        Err(_) => Source::Withdrawn(marketplace.clone()),
    }
}

pub(crate) fn updates(state: &AppState) -> AppResult<Value> {
    // Sans espace ouvert, il n’y a simplement rien à mettre à jour.
    let Some(space) = state.try_space() else { return Ok(json!([])) };
    let marketplaces = load(state)?;
    let own_policies = update_policy::read_space(&space);
    let mut entries = Vec::new();
    for module_id in space.module_ids() {
        let Ok(manifest) = space.module(&module_id) else { continue };
        let Some(origin) = manifest.origin.clone().filter(|origin| !origin.detached) else { continue };
        let current = if origin.version.is_empty() { manifest.version.clone() } else { origin.version.clone() };
        let mut entry = json!({
            "module": module_id,
            "name": display_name(&manifest),
            "current": current,
            "available": null,
            "pinned": origin.pinned,
            "sourceMissing": false,
            "withdrawn": false,
            "marketplace": null,
            "marketplaceName": null,
            "source": origin.marketplace,
            "notes": "",
            "changes": changes(&manifest, &manifest),
            "dependencies": [],
            "blocked": null,
            "locallyModified": locally_modified(&space, &module_id, &origin),
            "edited": origin.edited,
            "policy": null,
            "approval": [],
            "major": false,
            "rollback": module_files::has_manifest(&previous_store::dir(&space, &module_id)),
        });
        let marketplace_id = marketplaces.iter().find(|marketplace| same_url(&marketplace.url, &origin.marketplace)).map(|marketplace| marketplace.id.clone());
        entry["policy"] = json!(update_policy::of_module(&space, &module_id, origin.pinned, marketplace_id.as_deref()));
        // Pour la fiche : sa politique propre (figé = bloquée), et celle de son marketplace qu’il reprend sinon.
        let own = if origin.pinned { Some(update_policy::Policy::Blocked) } else { own_policies.modules.get(&module_id).copied() };
        entry["ownPolicy"] = json!(own);
        entry["inheritedPolicy"] = json!(update_policy::of_marketplace(&space, "modules", marketplace_id.as_deref()));
        match source_of(state, &marketplaces, &module_id, &origin) {
            Source::Unplugged => entry["sourceMissing"] = json!(true),
            Source::Withdrawn(marketplace) => {
                entry["withdrawn"] = json!(true);
                entry["marketplace"] = json!(marketplace.id);
                entry["marketplaceName"] = json!(marketplace.name);
            }
            Source::Present { marketplace, dir, manifest: available } => {
                entry["marketplace"] = json!(marketplace.id);
                entry["marketplaceName"] = json!(marketplace.name);
                if is_newer(&available.version, &current) {
                    let clone = clone_dir(state, &marketplace.id);
                    let broken = breaking_dependents(Some(&space), &module_id, &available.version, &[]);
                    match broken_message(Some(&space), &module_id, &available.version, &broken) {
                        Some(message) => entry["blocked"] = json!(message),
                        None => match dependency_plan(Some(&space), &clone, &marketplace, &available) {
                            Ok(steps) => {
                                entry["approval"] =
                                    json!(approval_reasons(&space.module_dir(&module_id), &manifest, &dir, &available, &steps));
                                entry["dependencies"] = json!(steps);
                            }
                            Err(error) => entry["blocked"] = json!(error.message),
                        },
                    }
                    entry["available"] = json!(available.version);
                    entry["major"] = json!(is_major_step(&available.version, &current));
                    entry["notes"] = json!(notes_since(&dir, Some(&current)));
                    entry["changes"] = changes(&manifest, &available);
                }
            }
        }
        entries.push(entry);
    }
    Ok(Value::Array(entries))
}

/// Ce que l’utilisateur a accepté pour une mise à jour.
#[derive(Debug, Clone, Default)]
pub(super) struct Wanted {
    /// « Remplacer mes changements » : un module modifié sur place perd ses changements.
    pub(super) replace: bool,
    /// Version vue et acceptée ; une autre version arrivée entre-temps refuse la mise à jour.
    pub(super) version: Option<String>,
    /// Rafraîchir d’abord le marketplace (faux quand un plan vient de le faire).
    pub(super) fetch: bool,
}

/// Remplace un module installé par la version que propose son marketplace, avec ses dépendances, d’un seul tenant
/// et sans commit. Les données du module vivent dans `.alfred/`, hors de son dossier : seul le choix de le figer est
/// à conserver. Un module modifié sur place (avec accord, ou retouché à la main) ne perd ses changements que si
/// l’utilisateur a choisi « Remplacer mes changements ».
pub(super) fn update_one(state: &AppState, space: &Space, module_id: &str, wanted: &Wanted) -> AppResult<Value> {
    let (manifest, origin) = installed_module(space, module_id)?;
    let name = display_name(&manifest).to_string();
    if !wanted.replace && (origin.edited || locally_modified(space, module_id, &origin)) {
        return Err(AppError::new(format!(
            "Le module « {name} » est modifié sur place : la mise à jour remplacerait ses changements. Choisir dans sa fiche de remplacer ses changements ou de garder sa version."
        )));
    }
    let marketplaces = load(state)?;
    if wanted.fetch {
        if let Some(marketplace) = marketplaces.iter().find(|marketplace| same_url(&marketplace.url, &origin.marketplace)) {
            fresh(state, marketplace, crate::kernel::i18n::fr("Mise à jour"))?;
        }
    }
    let (marketplace, dir, available) = match source_of(state, &marketplaces, module_id, &origin) {
        Source::Present { marketplace, dir, manifest } => (marketplace, dir, manifest),
        Source::Withdrawn(marketplace) => {
            return Err(AppError::new(format!(
                "Le module « {name} » n’est plus proposé par la source « {} ».",
                marketplace.name
            )))
        }
        Source::Unplugged => {
            return Err(AppError::new(format!(
                "La source de « {name} » n’est plus branchée. La rebrancher pour recevoir les mises à jour."
            )))
        }
    };
    let current = if origin.version.is_empty() { manifest.version.clone() } else { origin.version.clone() };
    if !is_newer(&available.version, &current) {
        return Err(AppError::new(format!("Le module « {name} » est déjà à jour (v{current}).")));
    }
    check_seen(&name, wanted.version.as_deref(), &available.version)?;
    let clone = clone_dir(state, &marketplace.id);
    let broken = breaking_dependents(Some(space), module_id, &available.version, &[]);
    if let Some(message) = broken_message(Some(space), module_id, &available.version, &broken) {
        return Err(AppError::new(message));
    }
    let steps = dependency_plan(Some(space), &clone, &marketplace, &available)?;
    let mut placements: Vec<Placement> =
        steps.iter().map(|step| Placement { id: step.module.clone(), source: clone.join(&step.module) }).collect();
    placements.push(Placement { id: module_id.to_string(), source: dir });
    let hide: Vec<String> = steps.iter().filter(|step| step.action == "install").map(|step| step.module.clone()).collect();
    let mut versions: Vec<(String, String)> = steps.iter().map(|step| (step.module.clone(), step.version.clone())).collect();
    versions.push((module_id.to_string(), available.version.clone()));
    // La version installée est gardée à part : « Revenir à la version d’avant » la remet.
    let kept = keep_previous(space, module_id, &origin)?;
    let replaced = replace_modules(
        state,
        space,
        &placements,
        &hide,
        |lock, fingerprints| {
            for (id, version) in &versions {
                let entry = lock.modules.entry(id.clone()).or_default();
                let fingerprint = fingerprints.get(id).map(String::as_str).unwrap_or_default();
                entry.origin = Some(imported_origin(&marketplace, &clone, id, version, entry.origin.as_ref(), fingerprint));
            }
        },
        &mut |_| {},
    );
    if let Err(error) = replaced {
        module_files::discard(&kept);
        return Err(error);
    }
    promote_previous(space, module_id, &kept)?;
    let message = crate::kernel::i18n::fr(format!(
        "Mise à jour du module {} v{current} → v{}{}",
        display_name(&available),
        available.version,
        steps_summary(&steps)
    ));
    journal(state, space, module_id, &message);
    Ok(json!({ "module": module_id, "name": display_name(&available), "from": current, "to": available.version, "dependencies": steps }))
}

/// Une mise à jour acceptée dans le plan de « Tout mettre à jour » : le module et la version vue.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct PlannedUpdate {
    pub(super) module: String,
    pub(super) version: String,
}

/// Plan de « Tout mettre à jour », après un rafraîchissement de chaque marketplace : ce qui sera mis à jour (avec
/// ses dépendances), ce qui est gardé parce que modifié sur place (avec les fichiers changés), ce qui est bloqué
/// (et pourquoi), ce qui est figé, et les marketplaces injoignables. Rien n’est changé.
pub(super) fn update_plan(state: &AppState) -> AppResult<Value> {
    let space = state.space()?;
    // Un marketplace injoignable garde son erreur ; les autres sont vérifiés quand même.
    refresh(state, None)?;
    let entries = updates(state)?;
    let entries = entries.as_array().cloned().unwrap_or_default();
    let (mut update, mut kept, mut blocked, mut pinned) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for entry in &entries {
        let Some(module) = entry["module"].as_str() else { continue };
        if entry["available"].is_null() {
            continue;
        }
        let brief = json!({ "module": module, "name": entry["name"], "from": entry["current"], "to": entry["available"] });
        if entry["pinned"].as_bool().unwrap_or(false) {
            pinned.push(brief);
        } else if let Some(reason) = entry["blocked"].as_str() {
            let mut item = brief;
            item["reason"] = json!(reason);
            blocked.push(item);
        } else if entry["edited"].as_bool().unwrap_or(false) || entry["locallyModified"].as_bool().unwrap_or(false) {
            let files = space.module(module).ok().and_then(|manifest| manifest.origin).and_then(|origin| {
                changed_files_since(state, &space, module, &origin.marketplace, &origin.commit)
            });
            let mut item = brief;
            item["files"] = json!(files);
            item["edited"] = entry["edited"].clone();
            kept.push(item);
        } else {
            let mut item = brief;
            item["dependencies"] = entry["dependencies"].clone();
            item["notes"] = entry["notes"].clone();
            item["changes"] = entry["changes"].clone();
            item["marketplaceName"] = entry["marketplaceName"].clone();
            update.push(item);
        }
    }
    // Un module mis à jour avec un autre (sa dépendance) n’a pas de ligne à lui.
    let carried: BTreeSet<String> = update
        .iter()
        .flat_map(|item| item["dependencies"].as_array().cloned().unwrap_or_default())
        .filter_map(|step| step["module"].as_str().map(str::to_string))
        .collect();
    update.retain(|item| !item["module"].as_str().is_some_and(|module| carried.contains(module)));
    let used: BTreeSet<String> = entries.iter().filter_map(|entry| entry["source"].as_str().map(str::to_string)).collect();
    let unreachable: Vec<Value> = load(state)?
        .into_iter()
        .filter(|marketplace| marketplace.error.is_some() && used.iter().any(|url| same_url(url, &marketplace.url)))
        .map(|marketplace| json!({ "marketplace": marketplace.id, "name": marketplace.name, "message": marketplace.error }))
        .collect();
    Ok(json!({ "update": update, "kept": kept, "blocked": blocked, "pinned": pinned, "unreachable": unreachable }))
}

/// Applique « Tout mettre à jour » : les modules acceptés dans le plan (sinon, tout ce qu’un plan frais propose),
/// chacun avec ses dépendances, d’un seul tenant. Un module qui échoue reste tel quel ; les autres continuent.
pub(super) fn update_all(state: &AppState, accepted: Option<Vec<PlannedUpdate>>) -> AppResult<Value> {
    let space = state.space()?;
    let accepted = match accepted {
        Some(accepted) => accepted,
        None => update_plan(state)?["update"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| {
                Some(PlannedUpdate { module: item["module"].as_str()?.to_string(), version: item["to"].as_str()?.to_string() })
            })
            .collect(),
    };
    let (mut updated, mut failed) = (Vec::new(), Vec::new());
    for planned in accepted {
        let name = space.module(&planned.module).map(|manifest| display_name(&manifest).to_string()).unwrap_or_else(|_| planned.module.clone());
        // Déjà amené à cette version avec un autre module (sa dépendance) : rien à refaire.
        let current = space.module(&planned.module).ok().and_then(|manifest| manifest.origin).map(|origin| origin.version);
        if current.as_deref().is_some_and(|current| !is_newer(&planned.version, current)) {
            updated.push(json!({ "module": planned.module, "name": name, "from": current, "to": current, "already": true }));
            continue;
        }
        let wanted = Wanted { replace: false, version: Some(planned.version.clone()), fetch: false };
        match update_one(state, &space, &planned.module, &wanted) {
            Ok(result) => updated.push(result),
            Err(error) => failed.push(json!({ "module": planned.module, "name": name, "message": error.message })),
        }
    }
    if !updated.is_empty() {
        state.emit("space:changed", Value::Null);
    }
    Ok(json!({ "updated": updated, "failed": failed }))
}

/// Ce qui demande l’accord avant une mise à jour automatique : une fonction ajoutée ou changée (déclaration, ou
/// fichier sous `functions/`), un nouvel accès (client, outil, webhook, tâche planifiée), un module ajouté avec lui.
pub(super) fn approval_reasons(installed_dir: &Path, installed: &ModuleManifest, available_dir: &Path, available: &ModuleManifest, steps: &[DependencyStep]) -> Vec<String> {
    let declarations = |manifest: &ModuleManifest| -> BTreeMap<String, Value> {
        manifest.functions.iter().map(|function| (function.id.clone(), serde_json::to_value(function).unwrap_or(Value::Null))).collect()
    };
    let (before, after) = (declarations(installed), declarations(available));
    let mut reasons: Vec<String> = after
        .iter()
        .filter(|(id, declaration)| before.get(*id) != Some(*declaration))
        .map(|(id, _)| format!("fonction {id}"))
        .collect();
    let files = |dir: &Path| -> BTreeMap<String, Vec<u8>> {
        let root = dir.join("functions");
        module_files::list(&root).into_iter().filter_map(|relative| Some((relative.clone(), module_files::content(&root, &relative)?))).collect()
    };
    let (old_files, new_files) = (files(installed_dir), files(available_dir));
    for (name, bytes) in &new_files {
        if old_files.get(name) != Some(bytes) {
            reasons.push(format!("functions/{name}"));
        }
    }
    let known = accesses(installed);
    for access in accesses(available) {
        if !known.iter().any(|existing| existing.kind == access.kind && existing.id == access.id) {
            reasons.push(access.label);
        }
    }
    for step in steps.iter().filter(|step| step.action == "install") {
        reasons.push(crate::kernel::i18n::fr(format!("module ajouté : {}", step.name)));
    }
    reasons.sort();
    reasons.dedup();
    // Une nouvelle version majeure (version sémantique de `module.json`) attend toujours l’accord, même sans
    // fonction changée : elle peut casser ce qui s’appuie sur le module.
    if is_major_step(&available.version, &installed.version) {
        reasons.insert(0, crate::kernel::i18n::fr(format!("nouvelle version majeure {}", available.version)));
    }
    reasons
}
