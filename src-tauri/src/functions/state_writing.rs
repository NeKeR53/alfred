//! Écrire dans le magasin : un objet sous sa clé d’entité, la valeur d’un état (remplacée ou fusionnée), puis
//! l’annonce aux abonnés.

use serde_json::{json, Value};

use crate::functions::state_store::{flush, set, valid_entry, Changes, Meta, CHANGED};
use crate::functions::state_targets::{entity_key, entity_version, id_text, params_of, state_key, state_version, Scope};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use crate::space::api::{EntityDecl, ModuleManifest, StateDecl};

/// Range un objet sous sa clé d’entité, fusionné champ par champ avec celui déjà rangé (une liste qui rend moins de
/// champs que le détail ne les efface pas). Rend son identifiant.
fn upsert(changes: &mut Changes, scope: &Scope, owner: &str, entity: &EntityDecl, object: &Value) -> Option<String> {
    let fields = object.as_object()?;
    let id = id_text(fields.get(entity.key_field())?)?;
    let key = entity_key(scope, owner, &entity.id, &id);
    let merged = match valid_entry(&key, &entity_version(entity)).map(|(value, _, _)| value) {
        Some(Value::Object(mut old)) => {
            for (name, value) in fields {
                old.insert(name.clone(), value.clone());
            }
            Value::Object(old)
        }
        _ => object.clone(),
    };
    let event = (
        format!("{owner}/entite.{}", entity.id),
        json!({ "entity": format!("{owner}/{}", entity.id), "id": id, "instance": scope.instance, "examples": scope.examples }),
    );
    set(changes, key, merged, Some(event), &Meta::entity(owner, scope, entity));
    Some(id)
}

pub(super) fn upsert_all(changes: &mut Changes, scope: &Scope, owner: &str, entity: &EntityDecl, value: &Value) -> Vec<String> {
    match value {
        Value::Array(items) => items.iter().filter_map(|item| upsert(changes, scope, owner, entity, item)).collect(),
        Value::Object(_) => upsert(changes, scope, owner, entity, value).into_iter().collect(),
        _ => Vec::new(),
    }
}

/// Fusionne des changements dans un état (lecture incrémentale) : pour une liste d’entités, `changed` (ou la liste
/// rendue) met à jour les objets et ajoute en tête les identifiants nouveaux, `removed` retire des identifiants ; pour
/// une valeur objet, les champs rendus remplacent les anciens ; sinon la valeur rendue remplace l’état.
pub(crate) fn merge_state(
    changes: &mut Changes,
    manifest: &ModuleManifest,
    scope: &Scope,
    declared: &StateDecl,
    sub: &str,
    output: &Value,
) -> AppResult<()> {
    let owner = manifest.id.as_str();
    let key = state_key(scope, owner, &declared.id, sub);
    let current = valid_entry(&key, &state_version(manifest, declared)).map(|(value, _, _)| value);
    let merged = match &declared.entity {
        Some(entity_id) => {
            let entity = manifest.entities.iter().find(|entity| &entity.id == entity_id).ok_or_else(|| {
                AppError::new(format!("L’état « {} » liste des « {entity_id} », type d’entité non déclaré.", declared.id))
            })?;
            let (changed, removed) = match output {
                Value::Array(_) => (output.clone(), Value::Null),
                Value::Object(fields) if fields.contains_key("changed") || fields.contains_key("removed") => (
                    fields.get("changed").cloned().unwrap_or_else(|| json!([])),
                    fields.get("removed").cloned().unwrap_or(Value::Null),
                ),
                _ => (declared.items.as_deref().and_then(|field| output.get(field)).cloned().unwrap_or_else(|| json!([])), Value::Null),
            };
            let fresh = upsert_all(changes, scope, owner, entity, &changed);
            let removed: Vec<String> = removed.as_array().into_iter().flatten().filter_map(id_text).collect();
            let mut ids: Vec<String> = current.as_ref().and_then(Value::as_array).into_iter().flatten().filter_map(id_text).collect();
            let known: std::collections::HashSet<String> = ids.iter().cloned().collect();
            let added: Vec<String> = fresh.into_iter().filter(|id| !known.contains(id)).collect();
            ids.retain(|id| !removed.contains(id));
            let mut next = added;
            next.extend(ids);
            Value::Array(next.into_iter().map(Value::String).collect())
        }
        None => match (current, output) {
            (Some(Value::Object(mut old)), Value::Object(fields)) => {
                for (name, value) in fields {
                    old.insert(name.clone(), value.clone());
                }
                Value::Object(old)
            }
            _ => output.clone(),
        },
    };
    let event = state_event(owner, declared, scope, sub);
    set(changes, key, merged, Some(event), &Meta::state(manifest, scope, declared));
    Ok(())
}

pub(super) fn state_event(owner: &str, declared: &StateDecl, scope: &Scope, sub: &str) -> (String, Value) {
    (
        format!("{owner}/etat.{}", declared.id),
        json!({ "state": format!("{owner}/{}", declared.id), "params": params_of(sub), "key": sub, "instance": scope.instance, "examples": scope.examples }),
    )
}

/// Écrit la valeur d’un état : pour une liste d’entités, les objets vont au magasin et l’état garde leurs identifiants.
pub(crate) fn write_state(
    changes: &mut Changes,
    manifest: &ModuleManifest,
    scope: &Scope,
    declared: &StateDecl,
    sub: &str,
    value: &Value,
) -> AppResult<()> {
    let owner = manifest.id.as_str();
    let stored = match &declared.entity {
        Some(entity_id) => {
            let entity = manifest.entities.iter().find(|entity| &entity.id == entity_id).ok_or_else(|| {
                AppError::new(format!("L’état « {} » liste des « {entity_id} », type d’entité non déclaré.", declared.id))
            })?;
            let list = match &declared.items {
                Some(field) => value.get(field).unwrap_or(&Value::Null),
                None => value,
            };
            if !list.is_array() {
                return Err(AppError::new(format!(
                    "L’état « {} » attend une liste d’objets{} : la valeur reçue n’en est pas une.",
                    declared.id,
                    declared.items.as_deref().map(|field| format!(" dans « {field} »")).unwrap_or_default()
                )));
            }
            Value::Array(upsert_all(changes, scope, owner, entity, list).into_iter().map(Value::String).collect())
        }
        None => value.clone(),
    };
    let event = state_event(owner, declared, scope, sub);
    set(changes, state_key(scope, owner, &declared.id, sub), stored, Some(event), &Meta::state(manifest, scope, declared));
    Ok(())
}

/// Annonce les changements aux coquilles, au bus d’événements et aux automatisations déclenchées par un état.
pub(crate) fn announce(state: &std::sync::Arc<AppState>, space: &Space, changes: Changes) {
    flush();
    if changes.keys.is_empty() {
        return;
    }
    state.emit(CHANGED, json!({ "keys": changes.keys }));
    for (event, payload) in changes.events {
        if let Err(error) = crate::functions::event_publishing::publish_internal(space, &event, &payload) {
            log::error!("bus d’événements, {event} : {}", error.message);
        }
        if event.contains("/etat.") {
            state.port::<dyn crate::functions::api::StateWatchers>().state_changed(state, &payload);
        }
    }
    crate::functions::event_publishing::kick();
}
