//! La version d’avant d’un module : la garder à la mise à jour, puis la remettre.

use super::adapters::{module_files, previous_store};
use std::path::Path;
use std::path::PathBuf;
use serde_json::Value;
use serde_json::json;
use crate::kernel::error::AppError;
use crate::kernel::error::AppResult;
use crate::kernel::space::Origin;
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use crate::marketplace::update_policy;
use super::manifests::display_name;
use super::install::installed_module;
use super::placement::{Placement, journal, replace_modules};
use super::sources::{load, same_url};

/// Copie le module installé à côté (`<id>.next`), avec son origine ; il devient la version d’avant si la mise à
/// jour réussit.
pub(super) fn keep_previous(space: &Space, module_id: &str, origin: &Origin) -> AppResult<PathBuf> {
    let next = previous_store::next_dir(space, module_id);
    if module_files::present(&next) {
        module_files::remove(&next)?;
    }
    module_files::copy(&space.module_dir(module_id), &next)?;
    previous_store::note_origin(&next, &serde_json::to_string_pretty(origin)?)?;
    Ok(next)
}

pub(super) fn promote_previous(space: &Space, module_id: &str, kept: &Path) -> AppResult<()> {
    let previous = previous_store::dir(space, module_id);
    if module_files::present(&previous) {
        module_files::remove(&previous)?;
    }
    previous_store::keep_origin(space, module_id, kept)?;
    module_files::rename(kept, &previous)
}

/// Remet la version d’avant d’un module, d’un seul tenant, et la note au journal. Un module en Automatique passe en
/// Manuelle : la version écartée ne revient pas seule.
pub(super) fn rollback(state: &AppState, module_id: &str) -> AppResult<Value> {
    let space = state.space()?;
    let (manifest, current) = installed_module(&space, module_id)?;
    let previous = previous_store::dir(&space, module_id);
    let saved: Origin = previous_store::origin(&space, module_id)
        .and_then(|text| serde_json::from_str(&text).ok())
        .filter(|_| module_files::has_manifest(&previous))
        .ok_or_else(|| AppError::new(format!("Aucune version d’avant de « {} » à remettre.", display_name(&manifest))))?;
    let marketplace_id =
        load(state)?.into_iter().find(|marketplace| same_url(&marketplace.url, &current.marketplace)).map(|marketplace| marketplace.id);
    let policy = update_policy::of_module(&space, module_id, current.pinned, marketplace_id.as_deref());
    let placements = [Placement { id: module_id.to_string(), source: previous.clone() }];
    replace_modules(
        state,
        &space,
        &placements,
        &[],
        |lock, fingerprints| {
            let entry = lock.modules.entry(module_id.to_string()).or_default();
            let fingerprint = fingerprints.get(module_id).cloned().unwrap_or_default();
            entry.origin = Some(Origin { fingerprint, pinned: current.pinned, ..saved.clone() });
        },
        &mut |_| {},
    )?;
    module_files::discard(&previous);
    previous_store::forget_origin(&space, module_id);
    update_policy::hold_after_rollback(&space, "modules", module_id, policy)?;
    let message = crate::kernel::i18n::fr(format!("Retour du module {} à la version d’avant : v{} → v{}", display_name(&manifest), current.version, saved.version));
    journal(state, &space, module_id, &message);
    state.emit("space:changed", Value::Null);
    Ok(json!({ "module": module_id, "from": current.version, "to": saved.version }))
}
