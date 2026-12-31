//! Poser des modules dans l’espace d’un seul tenant : tous, ou aucun.

use super::adapters::module_files;
use std::collections::BTreeMap;
use std::path::PathBuf;
use serde_json::json;
use crate::kernel::error::AppError;
use crate::kernel::error::AppResult;
use crate::functions::api::Functions;
use crate::functions::api::Held;
use crate::marketplace::module_lock;
use crate::marketplace::module_lock::Lock;
use crate::kernel::space as types;
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use crate::kernel::app_db;

pub(super) fn journal(state: &AppState, space: &Space, module: &str, summary: &str) {
    if let Ok(db) = state.app_db.lock() {
        let _ = app_db::record_journal(
            &db,
            &app_db::JournalEntry {
                space: &space.root.to_string_lossy(),
                kind: "module",
                subject: module,
                status: "ok",
                duration_ms: None,
                summary,
                detail: None,
            },
        );
    }
}

/// Un module à poser dans l’espace : son identifiant et le dossier d’où le copier (dans le clone du marketplace).
pub(super) struct Placement {
    pub(super) id: String,
    pub(super) source: PathBuf,
}

/// Avant de remplacer ou de retirer des modules : leurs tâches de fond attendent, leurs fonctions en cours (scripts)
/// et leur noyau Python s’arrêtent. Sous Windows, un processus qui tient un fichier ou le dossier d’un module en
/// empêche le renommage. Les pages, servies fichier par fichier, ne tiennent rien ouvert : l’événement
/// `modules:replacing` les prévient, `space:changed` les recharge ensuite. La garde rendue relâche les tâches.
pub(super) fn release_modules(state: &AppState, space: &Space, ids: &[String]) -> Held {
    let existing: Vec<String> = ids.iter().filter(|id| module_files::present(&space.module_dir(id))).cloned().collect();
    let functions = state.port::<dyn Functions>();
    let hold = functions.hold(&existing);
    if existing.is_empty() {
        return hold;
    }
    state.emit("modules:replacing", json!({ "modules": existing }));
    let dirs: Vec<PathBuf> = existing.iter().map(|id| space.module_dir(id)).collect();
    functions.stop(&existing, &dirs, crate::kernel::i18n::fr("Module remplacé ou retiré."));
    hold
}

/// Pose plusieurs modules d’un seul tenant : tous, ou aucun. Les copies sont préparées à côté (`.alfred/tmp`), les
/// dossiers remplacés y sont mis de côté par un renommage, les nouveaux prennent leur place, puis `record` inscrit
/// le tout dans `alfred.lock.json` (écrit en dernier, d’un seul geste) avec l’empreinte de chaque copie. Au moindre
/// échec, les anciens dossiers reviennent, les nouveaux repartent et le fichier verrouillé n’est pas touché. Les
/// anciens ne sont supprimés qu’à la fin.
///
/// Jamais en supprimant d’abord : sous Windows, un fichier encore ouvert arrête une suppression au milieu et laissait
/// un module sans `module.json`, absent du menu mais dont le dossier bloquait la réimportation ; un renommage échoue
/// en entier, ou réussit. `hide` : modules nouvellement posés à masquer du menu (dépendances). `before_place(i)`
/// n’existe que pour faire échouer la i-ème pose dans les tests.
pub(super) fn replace_modules(
    state: &AppState,
    space: &Space,
    placements: &[Placement],
    hide: &[String],
    record: impl FnOnce(&mut Lock, &BTreeMap<String, String>),
    before_place: &mut dyn FnMut(usize),
) -> AppResult<()> {
    let tmp = module_files::staging_area(space)?;
    let mut staged: Vec<PathBuf> = Vec::new();
    let mut fingerprints = BTreeMap::new();
    for placement in placements {
        let staging = tmp.join(format!("{}-{}", placement.id, uuid::Uuid::new_v4().simple()));
        staged.push(staging.clone());
        if let Err(error) = module_files::copy(&placement.source, &staging) {
            for dir in &staged {
                module_files::discard(dir);
            }
            return Err(error);
        }
        fingerprints.insert(placement.id.clone(), module_lock::dir_fingerprint(&staging));
    }
    // Un module ne pose jamais de skill : un skill est une dépendance, que l’utilisateur installe lui-même.

    let ids: Vec<String> = placements.iter().map(|placement| placement.id.clone()).collect();
    let _hold = release_modules(state, space, &ids);
    let layout_before = if hide.is_empty() { None } else { module_files::layout(space) };
    let mut aside: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut placed: Vec<(PathBuf, PathBuf)> = Vec::new();
    let undo = |aside: &[(PathBuf, PathBuf)], placed: &[(PathBuf, PathBuf)]| {
        for (target, staging) in placed.iter().rev() {
            if module_files::rename(target, staging).is_err() {
                module_files::discard(target);
            }
        }
        for (target, kept) in aside.iter().rev() {
            if let Err(error) = module_files::rename(kept, target) {
                log::error!("module non remis en place ({}) : il est dans {}", error.message, kept.display());
            }
        }
        for dir in &staged {
            module_files::discard(dir);
        }
        if let Some(layout) = &layout_before {
            module_files::restore_layout(space, layout);
        }
    };

    module_files::create_modules_dir(space)?;
    for placement in placements {
        let target = space.module_dir(&placement.id);
        if !module_files::present(&target) {
            continue;
        }
        let kept = tmp.join(format!("{}-ancien-{}", placement.id, uuid::Uuid::new_v4().simple()));
        if let Err(error) = module_files::rename(&target, &kept) {
            undo(&aside, &placed);
            return Err(AppError::with_detail(
                format!(
                    "Le module « {} » est en cours d’utilisation : un de ses fichiers est ouvert. Rien n’a changé. Fermer ce qui l’utilise (ou relancer Alfred), puis réessayer.",
                    placement.id
                ),
                json!({ "error": error.message }),
            ));
        }
        aside.push((target, kept));
    }
    for (index, (placement, staging)) in placements.iter().zip(&staged).enumerate() {
        before_place(index);
        let target = space.module_dir(&placement.id);
        if let Err(error) = module_files::rename(staging, &target) {
            undo(&aside, &placed);
            return Err(AppError::with_detail(
                format!("Le module « {} » n’a pas pu être mis en place. Rien n’a changé.", placement.id),
                json!({ "error": error.message }),
            ));
        }
        placed.push((target, staging.clone()));
    }
    for id in hide {
        if let Err(error) = space.set_visibility(&types::module_key(id), true) {
            undo(&aside, &placed);
            return Err(error);
        }
    }
    if let Err(error) = module_lock::update(&space.root, |lock| record(lock, &fingerprints)) {
        undo(&aside, &placed);
        return Err(error);
    }
    // Les anciennes versions ne sont plus lues : si un fichier les retient encore, elles restent dans `.alfred/tmp`,
    // hors git.
    for (_, kept) in aside {
        module_files::discard(&kept);
    }
    Ok(())
}
