//! Le catalogue d’une source : ses modules, leur contenu et les accès qu’ils demandent.

use super::adapters::module_files;
use std::collections::BTreeSet;
use std::path::Path;
use serde::Serialize;
use serde_json::Value;
use serde_json::Map;
use serde_json::json;
use crate::kernel::error::AppError;
use crate::kernel::error::AppResult;
use crate::space::api::ModuleManifest;
use crate::kernel::space as types;
use crate::kernel::state::AppState;
use super::dependencies::dependency_plan;
use super::sources::{clone_dir, find, same_url};
use super::versions::notes_since;

/// Manifeste brut d’un dossier de module. Les copies passent par lui plutôt que par `ModuleManifest` pour ne
/// perdre aucun champ qu’une version plus récente d’Alfred aurait ajouté.
pub(super) fn read_manifest_map(dir: &Path) -> AppResult<Map<String, Value>> {
    let text = module_files::manifest_text(dir)
        .map_err(|_| AppError::new("Le manifeste du module (module.json) est introuvable."))?;
    serde_json::from_str(&text)
        .map_err(|error| AppError::new(format!("Le manifeste du module (module.json) est illisible : {error}")))
}

pub(super) fn typed_manifest(map: &Map<String, Value>, id: &str) -> AppResult<ModuleManifest> {
    let mut manifest: ModuleManifest = serde_json::from_value(Value::Object(map.clone()))
        .map_err(|error| AppError::new(format!("Le manifeste du module « {id} » est illisible : {error}")))?;
    // Le dossier fait foi, comme dans l’espace.
    manifest.id = id.to_string();
    Ok(manifest)
}

pub(super) fn display_name(manifest: &ModuleManifest) -> &str {
    if manifest.name.trim().is_empty() {
        &manifest.id
    } else {
        manifest.name.trim()
    }
}

pub(super) fn check_module_id(id: &str) -> AppResult<()> {
    if types::valid_id(id) {
        Ok(())
    } else {
        Err(AppError::new(format!("Identifiant de module invalide : « {id} ».")))
    }
}

/// Modules proposés par un marketplace : chaque dossier de la racine du dépôt qui contient un `module.json`.
pub(super) fn catalog_ids(clone: &Path) -> Vec<String> {
    let mut ids: Vec<String> = module_files::with_manifest(clone).into_iter().filter(|id| types::valid_id(id)).collect();
    ids.sort();
    ids
}

pub(super) fn catalog_manifest(clone: &Path, id: &str) -> AppResult<ModuleManifest> {
    typed_manifest(&read_manifest_map(&clone.join(id))?, id)
}

// ---------------------------------------------------------------------------------------------------------------
// Versions et notes


/// Ce qu’un module demande au-delà de ses propres pages : l’utilisateur doit le voir avant d’installer, et de
/// nouveau quand une mise à jour en ajoute.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub(super) struct Access {
    /// `module` (dépendance), `client`, `tool`, `webhook`, `schedule` ou `tables` (lecture des données du module
    /// qu’un `x-ajouts` complète).
    pub(super) kind: &'static str,
    pub(super) id: String,
    pub(super) label: String,
}

pub(super) fn accesses(manifest: &ModuleManifest) -> Vec<Access> {
    let label = |text: &str, id: &str| if text.trim().is_empty() { id.to_string() } else { text.trim().to_string() };
    let mut accesses = Vec::new();
    if let Some(base) = extended_module(manifest) {
        accesses.push(Access { kind: "tables", id: base.to_string(), label: crate::kernel::i18n::fr(format!("lecture des données du module « {base} »")) });
    }
    for requirement in &manifest.requires {
        accesses.push(Access {
            kind: "module",
            id: requirement.module.clone(),
            label: crate::kernel::i18n::fr(format!("fonctions et clients du module {}", requirement.describe())),
        });
    }
    for client in &manifest.clients {
        accesses.push(Access { kind: "client", id: client.id.clone(), label: label(&client.label, &client.id) });
    }
    for function in manifest.functions.iter().filter(|function| function.tool) {
        accesses.push(Access {
            kind: "tool",
            id: function.id.clone(),
            label: label(&function.description, &function.id),
        });
    }
    for webhook in &manifest.webhooks {
        accesses.push(Access { kind: "webhook", id: webhook.id.clone(), label: label(&webhook.description, &webhook.id) });
    }
    for schedule in &manifest.schedules {
        let cadence = match (&schedule.every_minutes, &schedule.every_seconds, &schedule.at) {
            (Some(minutes), _, _) => crate::kernel::i18n::fr(format!(" (toutes les {minutes} min)")),
            (None, Some(seconds), _) => crate::kernel::i18n::fr(format!(" (toutes les {seconds} s)")),
            (None, None, Some(at)) => crate::kernel::i18n::fr(format!(" (chaque jour à {at})")),
            (None, None, None) => String::new(),
        };
        accesses.push(Access {
            kind: "schedule",
            id: schedule.id.clone(),
            label: format!("{}{cadence}", label(&schedule.description, &schedule.id)),
        });
    }
    accesses
}

/// Module dont celui-ci lit les tables : un module `x-ajouts` complète `x` et lit ses données.
pub(super) fn extended_module(manifest: &ModuleManifest) -> Option<&str> {
    manifest.id.strip_suffix("-ajouts").filter(|base| !base.is_empty())
}

pub(super) fn describe(manifest: &ModuleManifest) -> Value {
    json!({
        "id": manifest.id,
        "extends": extended_module(manifest),
        "name": display_name(manifest),
        "version": manifest.version,
        "description": manifest.description,
        "pages": manifest.pages.iter().map(|page| json!({
            "id": page.id, "title": page.title, "description": page.description, "agent": page.agent.is_some(),
        })).collect::<Vec<_>>(),
        "functions": manifest.functions.iter().map(|function| json!({
            "id": function.id, "description": function.description, "tool": function.tool, "effect": function.effect,
        })).collect::<Vec<_>>(),
        "requires": manifest.requires,
        // Skills dont le module dépend : jamais livrés avec lui, ils s’installent avant de s’en servir.
        "skill": manifest.skill,
        "skills": manifest.skills,
        "clients": manifest.clients,
        "webhooks": manifest.webhooks,
        "schedules": manifest.schedules,
        "tools": manifest.functions.iter().filter(|function| function.tool).map(|function| json!({
            "id": function.id, "description": function.description,
        })).collect::<Vec<_>>(),
    })
}

pub(super) fn changes(installed: &ModuleManifest, available: &ModuleManifest) -> Value {
    let page_ids = |manifest: &ModuleManifest| manifest.pages.iter().map(|page| page.id.clone()).collect::<BTreeSet<_>>();
    let function_ids =
        |manifest: &ModuleManifest| manifest.functions.iter().map(|function| function.id.clone()).collect::<BTreeSet<_>>();
    let (old_pages, new_pages) = (page_ids(installed), page_ids(available));
    let (old_functions, new_functions) = (function_ids(installed), function_ids(available));
    let titles = |manifest: &ModuleManifest, other: &BTreeSet<String>| {
        manifest.pages.iter().filter(|page| !other.contains(&page.id)).map(|page| page.title.clone()).collect::<Vec<_>>()
    };
    let known = accesses(installed);
    let new_accesses: Vec<Access> = accesses(available)
        .into_iter()
        .filter(|access| !known.iter().any(|existing| existing.kind == access.kind && existing.id == access.id))
        .collect();
    json!({
        "pagesAdded": titles(available, &old_pages),
        "pagesRemoved": titles(installed, &new_pages),
        "functionsAdded": new_functions.difference(&old_functions).collect::<Vec<_>>(),
        "functionsRemoved": old_functions.difference(&new_functions).collect::<Vec<_>>(),
        "newAccesses": new_accesses,
    })
}

pub(super) fn modules(state: &AppState, id: &str) -> AppResult<Value> {
    let marketplace = find(state, id)?;
    let clone = clone_dir(state, &marketplace.id);
    let space = state.try_space();
    let mut modules = Vec::new();
    for module_id in catalog_ids(&clone) {
        let manifest = match catalog_manifest(&clone, &module_id) {
            Ok(manifest) => manifest,
            Err(error) => {
                modules.push(json!({ "id": module_id, "name": module_id, "error": error.message }));
                continue;
            }
        };
        let local = space.as_ref().and_then(|space| space.module(&module_id).ok());
        let installed = local.as_ref().and_then(|local| {
            local
                .origin
                .as_ref()
                .filter(|origin| !origin.detached && same_url(&origin.marketplace, &marketplace.url))
                .map(|origin| origin.version.clone())
        });
        // Module développé dans cet espace de travail et publié sur ce marketplace : c’est le sien, pas un conflit.
        let own = local.as_ref().filter(|local| local.origin.is_none() || local.origin.as_ref().is_some_and(|o| o.detached)).and_then(|local| {
            local
                .published
                .iter()
                .find(|publication| same_url(&publication.marketplace, &marketplace.url))
                .map(|publication| json!({ "version": publication.version, "local": local.version }))
        });
        let mut entry = describe(&manifest);
        entry["notes"] = json!(notes_since(&clone.join(&module_id), None));
        // Un module de même identifiant venu d’ailleurs (local, détaché, autre marketplace) bloque l’importation.
        entry["conflict"] = json!(local.is_some() && installed.is_none() && own.is_none());
        entry["own"] = own.unwrap_or(Value::Null);
        match dependency_plan(space.as_ref(), &clone, &marketplace, &manifest) {
            Ok(steps) => entry["dependencies"] = json!(steps),
            Err(error) => {
                entry["dependencies"] = json!([]);
                entry["blocked"] = json!(error.message);
            }
        }
        entry["installed"] = json!(installed);
        modules.push(entry);
    }
    Ok(Value::Array(modules))
}
