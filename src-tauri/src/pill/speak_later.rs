//! Une phrase à dire à la voix, en arrière-plan.

use std::sync::Arc;

use crate::kernel::state::AppState;
#[cfg(not(test))]
use crate::voice::api::Speech;

/// Dit la phrase que l’utilisateur a demandé à entendre, à son tour.
#[cfg(not(test))]
pub(super) fn say_later(state: Arc<AppState>, phrase: String, speaker: crate::voice::api::Speaker) {
    super::background(async move {
        if let Err(error) = state.port::<dyn Speech>().say_in_turn(&state, &phrase, false, &speaker).await {
            log::warn!("Retour d’un travail de fond non dit : {}", error.message);
        }
    });
}

/// Ce que la voix dirait, tous tests confondus : chacun cherche ses propres mots.
#[cfg(test)]
pub(super) static HEARD: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Les tests n’ont pas de voix : ce qu’elle dirait.
#[cfg(test)]
pub(super) fn say_later(_: Arc<AppState>, phrase: String, _: crate::voice::api::Speaker) {
    HEARD.lock().unwrap().push(phrase);
}
