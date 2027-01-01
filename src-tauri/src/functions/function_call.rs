//! L’appel d’une fonction, de bout en bout : son exécution, puis les états que sa sortie alimente ou périme.

use std::sync::Arc;

use serde_json::Value;

use crate::functions::function_run::{call_unfed, split};
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

/// Appelle une fonction depuis Rust (agent, webhook, planification) : l’interface l’exécute et renvoie sa sortie.
/// Le module de la fonction réglé en mode « données d’exemple », l’appel en suit le mode.
pub async fn call(state: &Arc<AppState>, reference: &str, input: Value, caller: &str) -> AppResult<Value> {
    call_in(state, reference, input, caller, false).await
}

/// Comme `call` ; `examples` : l’appelant montre des données d’exemple, et l’appel aussi, quel que soit le réglage
/// du module appelé (une dépendance suit le mode du module qui l’appelle). Une fonction de connecteur rend alors
/// son exemple sans être lancée ; une autre s’exécute, et ce qu’elle appelle reste en mode exemple.
pub async fn call_in(state: &Arc<AppState>, reference: &str, input: Value, caller: &str, examples: bool) -> AppResult<Value> {
    let fed_input = input.clone();
    let result = call_unfed(state, reference, input, caller, examples).await;
    let space = state.space()?;
    let examples = examples || split(reference).is_ok_and(|(module, _)| state.port::<dyn crate::functions::api::Examples>().examples_on(state, module));
    // La sortie d’une lecture alimente l’état qu’elle déclare (`state_feeding.rs`), quel que soit l’appelant.
    if let Ok(output) = &result {
        if let Err(error) = crate::functions::state_feeding::feed(state, &space, reference, &fed_input, None, examples, output) {
            log::error!("état alimenté par {reference} : {}", error.message);
        }
    }
    // Une écriture (sans objet rendu) : le fournisseur rafraîchit ses états suivis.
    if let Ok((module, function)) = split(reference) {
        let write = space.module(module).ok().and_then(|manifest| {
            manifest.functions.iter().find(|declared| declared.id == function).map(|declared| {
                declared.effect != Some(crate::space::api::Effect::Read) && declared.entity.is_none()
            })
        });
        if write == Some(true) {
            crate::functions::refresh_registry::module_written(state, module, Some(function));
        }
    }
    result
}
