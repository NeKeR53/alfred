//! La sortie d’une fonction alimente l’état ou l’entité qu’elle déclare.

use serde_json::{Map, Value};

use crate::functions::state_store::Changes;
use crate::functions::state_targets::{need_of, params_key, resolve_instance, Scope};
use crate::functions::state_writing::{announce, upsert_all, write_state};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space::Space;
use crate::kernel::state::AppState;

/// La sortie d’une fonction met à jour l’état ou l’entité qu’elle déclare (`state`, `entity`, `param`). Appelé par
/// le cœur après chaque fonction qu’il lance (`functions::call_in`) et par la coquille après une fonction TypeScript
/// (`states.feed`). Une fonction qui ne déclare rien ne change rien.
pub fn feed(
    state: &std::sync::Arc<AppState>,
    space: &Space,
    reference: &str,
    input: &Value,
    accounts: Option<&Map<String, Value>>,
    examples: bool,
    output: &Value,
) -> AppResult<()> {
    let Some((owner, id)) = reference.split_once('/') else { return Ok(()) };
    let manifest = space.module(owner)?;
    let Some(declared) = manifest.functions.iter().find(|function| function.id == id) else { return Ok(()) };
    if declared.state.is_none() && declared.entity.is_none() {
        return Ok(());
    }
    let examples = examples || state.port::<dyn crate::functions::api::Examples>().examples_on(state, owner);
    let wanted = |need: Option<&str>| -> Option<String> {
        input
            .get("instance")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| need.and_then(|need| accounts.and_then(|accounts| accounts.get(need))).and_then(Value::as_str).map(str::to_string))
    };
    let scope_for = |client: Option<&str>| {
        let need = need_of(&manifest, client);
        let (client, instance) = resolve_instance(state, space, owner, need.as_deref(), wanted(need.as_deref()));
        Scope { space: space.root.to_string_lossy().to_string(), examples, instance, client }
    };
    let mut changes = Changes::default();
    // Une liste (ou une valeur) : seulement une lecture la remplace.
    if let (Some(state_id), Some(crate::space::api::Effect::Read)) = (&declared.state, declared.effect) {
        let state_decl = manifest.states.iter().find(|candidate| &candidate.id == state_id).ok_or_else(|| {
            AppError::new(format!("La fonction « {reference} » alimente « {state_id} », état non déclaré dans `states`."))
        })?;
        let sub = params_key(state_decl, input);
        write_state(&mut changes, &manifest, &scope_for(state_decl.client.as_deref()), state_decl, &sub, output)?;
    }
    // Un objet, ou des objets : une lecture d’un seul ticket, ou une écriture qui rend le ticket modifié.
    if let Some(entity_id) = &declared.entity {
        let entity = manifest.entities.iter().find(|entity| &entity.id == entity_id).ok_or_else(|| {
            AppError::new(format!("La fonction « {reference} » met à jour « {entity_id} », entité non déclarée dans `entities`."))
        })?;
        upsert_all(&mut changes, &scope_for(entity.client.as_deref()), owner, entity, output);
    }
    announce(state, space, changes);
    Ok(())
}
