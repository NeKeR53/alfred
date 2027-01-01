//! Installer, figer, détacher, modifier sur place et retirer un module.

use super::adapters::{clones, module_files};
use std::path::Path;
use serde_json::Value;
use serde_json::json;
use crate::kernel::error::AppError;
use crate::kernel::error::AppResult;
use crate::functions::api::Live;
use crate::marketplace::module_lock;
use crate::space::api as space_api;
use crate::space::api::ModuleManifest;
use crate::space::api::SpaceDatabase;
use crate::kernel::space as types;
use crate::kernel::space::Origin;
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use super::manifests::{catalog_manifest, check_module_id, display_name};
use super::dependencies::{dependency_plan, steps_summary};
use super::locking::{HELD, hold};
use super::placement::{Placement, journal, release_modules, replace_modules};
use super::sources::{Marketplace, clone_dir, find, fresh};
use super::versions::check_seen;

/// Origine d’un module posé depuis un marketplace ; le choix de le figer survit à la mise à jour.
pub(super) fn imported_origin(marketplace: &Marketplace, clone: &Path, id: &str, version: &str, previous: Option<&Origin>, fingerprint: &str) -> Origin {
    Origin {
        marketplace: marketplace.url.clone(),
        version: version.to_string(),
        commit: clones::last_commit(clone, id),
        detached: false,
        pinned: previous.is_some_and(|origin| origin.pinned && !origin.detached),
        edited: false,
        fingerprint: fingerprint.to_string(),
    }
}

pub(super) fn install(state: &AppState, marketplace_id: &str, module_id: &str, seen: Option<&str>) -> AppResult<Value> {
    let space = state.space()?;
    check_module_id(module_id)?;
    let marketplace = find(state, marketplace_id)?;
    if module_files::present(&space.module_dir(module_id)) {
        return Err(AppError::new(format!(
            "Un module « {module_id} » existe déjà dans l’espace de travail. Le retirer avant d’importer celui-ci."
        )));
    }
    fresh(state, &marketplace, crate::kernel::i18n::fr("Import"))?;
    let clone = clone_dir(state, &marketplace.id);
    let source = clone.join(module_id);
    if !module_files::has_manifest(&source) {
        return Err(AppError::new(format!(
            "Le module « {module_id} » n’existe pas (ou plus) dans la source « {} ».",
            marketplace.name
        )));
    }
    let manifest = catalog_manifest(&clone, module_id)?;
    check_seen(display_name(&manifest), seen, &manifest.version)?;
    let steps = dependency_plan(Some(&space), &clone, &marketplace, &manifest)?;
    let mut placements: Vec<Placement> =
        steps.iter().map(|step| Placement { id: step.module.clone(), source: clone.join(&step.module) }).collect();
    placements.push(Placement { id: module_id.to_string(), source });
    let hide: Vec<String> = steps.iter().filter(|step| step.action == "install").map(|step| step.module.clone()).collect();
    let mut versions: Vec<(String, String)> = steps.iter().map(|step| (step.module.clone(), step.version.clone())).collect();
    versions.push((module_id.to_string(), manifest.version.clone()));
    replace_modules(
        state,
        &space,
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
    )?;
    let message =
        crate::kernel::i18n::fr(format!("Import du module {} v{}{}", display_name(&manifest), manifest.version, steps_summary(&steps)));
    journal(state, &space, module_id, &message);
    state.emit("space:changed", Value::Null);
    Ok(json!({ "module": module_id, "version": manifest.version, "dependencies": steps }))
}

/// Module installé et toujours rattaché à son marketplace ; l’erreur dit pourquoi l’opération ne s’applique pas.
pub(super) fn installed_module(space: &Space, module_id: &str) -> AppResult<(ModuleManifest, Origin)> {
    let manifest = space.module(module_id)?;
    match manifest.origin.clone() {
        Some(origin) if !origin.detached => Ok((manifest, origin)),
        Some(_) => Err(AppError::new(format!(
            "Le module « {} » est détaché : il ne suit plus sa source.",
            display_name(&manifest)
        ))),
        None => Err(AppError::new(format!(
            "Le module « {} » est local : il ne vient d’aucune source.",
            display_name(&manifest)
        ))),
    }
}

/// Réécrit l’origine d’un module dans `alfred.lock.json`, sans toucher à son dossier ni commiter.
pub(super) fn write_origin(space: &Space, module_id: &str, origin: &Origin) -> AppResult<()> {
    module_lock::update(&space.root, |lock| {
        lock.modules.entry(module_id.to_string()).or_default().origin = Some(origin.clone());
    })
}

pub(super) fn pin(state: &AppState, module_id: &str, pinned: bool) -> AppResult<Value> {
    let space = state.space()?;
    let (_, mut origin) = installed_module(&space, module_id)?;
    if origin.pinned == pinned {
        return Ok(json!({ "module": module_id, "pinned": pinned }));
    }
    origin.pinned = pinned;
    write_origin(&space, module_id, &origin)?;
    state.emit("space:changed", Value::Null);
    Ok(json!({ "module": module_id, "pinned": pinned }))
}

/// Fige ou libère un module (politique « Bloquée »), sans toucher à son dossier ni commiter.
pub(crate) fn set_pinned(state: &AppState, space: &Space, module_id: &str, pinned: bool) -> AppResult<()> {
    let _clones = if HELD.with(|held| held.borrow().is_some()) { None } else { Some(hold()) };
    let (_, mut origin) = installed_module(space, module_id)?;
    if origin.pinned != pinned {
        origin.pinned = pinned;
        write_origin(space, module_id, &origin)?;
        state.emit("space:changed", Value::Null);
    }
    Ok(())
}

pub(super) fn detach(state: &AppState, module_id: &str) -> AppResult<Value> {
    let space = state.space()?;
    let (manifest, mut origin) = installed_module(&space, module_id)?;
    // L’origine reste inscrite : on sait d’où vient le module, il ne reçoit simplement plus rien.
    origin.detached = true;
    origin.pinned = false;
    origin.edited = false;
    write_origin(&space, module_id, &origin)?;
    journal(state, &space, module_id, &crate::kernel::i18n::fr(format!("Détachement du module {}", display_name(&manifest))));
    state.emit("space:changed", Value::Null);
    Ok(json!({ "module": module_id }))
}

/// L’utilisateur accepte de modifier sur place un module importé (depuis sa fiche, ou en répondant à l’agent). Le
/// module reste lié à son marketplace ; la prochaine mise à jour lui demandera le sort de ses changements.
pub(crate) fn allow_edits(state: &AppState, module_id: &str) -> AppResult<Value> {
    let space = state.space()?;
    let (manifest, mut origin) = installed_module(&space, module_id)?;
    if origin.edited {
        return Ok(json!({ "module": module_id, "edited": true }));
    }
    origin.edited = true;
    write_origin(&space, module_id, &origin)?;
    let message = crate::kernel::i18n::fr(format!("Modification sur place du module {} autorisée", display_name(&manifest)));
    journal(state, &space, module_id, &message);
    state.emit("space:changed", Value::Null);
    Ok(json!({ "module": module_id, "edited": true }))
}

pub(super) fn uninstall(state: &AppState, module_id: &str, delete_data: bool) -> AppResult<Value> {
    let space = state.space()?;
    let manifest = space.module(module_id)?;
    let dependents = space.dependents(module_id);
    if !dependents.is_empty() {
        let names: Vec<String> = dependents
            .iter()
            .map(|id| space.module(id).map(|module| display_name(&module).to_string()).unwrap_or_else(|_| id.clone()))
            .map(|name| format!("« {name} »"))
            .collect();
        return Err(AppError::new(format!(
            "Le module « {} » est utilisé par {} : retirer d’abord {}.",
            display_name(&manifest),
            names.join(", "),
            if names.len() > 1 { "ces modules" } else { "ce module" }
        )));
    }
    // Mis de côté d’un renommage avant d’être supprimé : un fichier encore ouvert fait échouer le retrait en entier,
    // sans laisser un module à moitié effacé.
    let hold = release_modules(state, &space, &[module_id.to_string()]);
    let tmp = module_files::staging_area(&space)?;
    let kept = tmp.join(format!("{module_id}-retire-{}", uuid::Uuid::new_v4().simple()));
    module_files::rename(&space.module_dir(module_id), &kept).map_err(|error| {
        AppError::with_detail(
            format!(
                "Le module « {} » est en cours d’utilisation : un de ses fichiers est ouvert. Rien n’a changé. Fermer ce qui l’utilise (ou relancer Alfred), puis réessayer.",
                display_name(&manifest)
            ),
            json!({ "error": error.message }),
        )
    })?;
    drop(hold);
    module_files::discard(&kept);
    module_lock::update(&space.root, |lock| {
        lock.modules.remove(module_id);
    })?;
    state.port::<dyn crate::accounts::api::Folders>().forget_module(state, module_id)?;
    state.port::<dyn crate::accounts::api::Consents>().forget_module(state, module_id)?;
    // Ses états gardés (mémoire et disque) partent avec lui.
    state.port::<dyn Live>().forget_module(state, &space, module_id);

    // La navigation et les liaisons de clients ne doivent plus désigner ce qui vient de disparaître.
    let prefix = format!("{module_id}/");
    let mut layout_owner = space.manifest()?;
    let layout = &mut layout_owner.layout;
    layout.sections.retain(|section| !section.starts_with(&prefix));
    layout.settings.retain(|page| !page.starts_with(&prefix));
    layout.tabs.retain(|section, _| !section.starts_with(&prefix));
    for pages in layout.tabs.values_mut() {
        pages.retain(|page| !page.starts_with(&prefix));
    }
    layout.overrides.retain(|key, _| {
        key != &types::module_key(module_id)
            && !key
                .strip_prefix("page:")
                .or_else(|| key.strip_prefix("section:"))
                .is_some_and(|target| target.starts_with(&prefix))
    });
    layout_owner.bindings.retain(|need, _| !need.starts_with(&prefix));
    space_api::forget_module(&mut layout_owner, module_id);
    space.write_manifest(&layout_owner)?;
    // Ses services et leurs comptes partent avec lui, sauf ceux qu’un autre module utilise encore.
    state.port::<dyn crate::accounts::api::ServiceSetup>().forget_unused(state, &space)?;

    let message = crate::kernel::i18n::fr(format!("Retrait du module {}", display_name(&manifest)));
    journal(state, &space, module_id, &message);
    // Ici et dans cet espace, pas à la réception d’un événement : perdu, il laisserait les données ; en retard, il
    // viserait l’espace ouvert entre-temps.
    let dropped = if delete_data { state.port::<dyn SpaceDatabase>().drop_module(&space, module_id) } else { Ok(()) };
    state.emit("module:uninstalled", json!({ "module": module_id, "deleteData": delete_data }));
    state.emit("space:changed", Value::Null);
    dropped.map_err(|error| {
        AppError::with_detail(
            format!("Le module « {} » est retiré, mais ses données n’ont pas pu être supprimées.", display_name(&manifest)),
            json!({ "error": error.message }),
        )
    })?;
    Ok(json!({ "module": module_id, "deleteData": delete_data }))
}
