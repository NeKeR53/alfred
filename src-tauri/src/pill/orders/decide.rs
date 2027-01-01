//! Les mots lus comme un ordre : les règles, puis Laya.






use super::super::order::{Order};
use super::reading::of_action;
use std::sync::Arc;
use crate::ai::api::{bare};
use super::super::ties::laya;
use crate::ai::api::{Source, ACTION_AGENT};
use crate::kernel::state::AppState;
use crate::voice::api as library;

/// Après les règles : Laya dit-elle une action faisable ? Elle reste alors dans la pastille jusqu’au passage des mots
/// ([`Pill::ordered`]). Devant une question qui attend, seuls les gestes lisent (accords).
pub(in crate::pill) async fn decide(state: &Arc<AppState>, text: &str) -> Option<Order> {
    // « Non, pas ça » : ce que Laya vient de faire ne se fait plus pour ces mots.
    const NOT_THAT: &str = "non pas ca|pas ca|c est pas ca|no not that|not that|nein nicht das|no eso no|no non quello";
    let said = bare(text);
    if NOT_THAT.split('|').any(|known| known == said) {
        let wrong = super::super::pill().acted_read.take();
        if let Some(wrong) = wrong {
            if let Err(error) = crate::kernel::blocking::run(|| state.port::<dyn crate::ai::api::Decisions>().learn(state, laya().action_id(&wrong), &wrong, ACTION_AGENT, Source::Correction)) {
                log::warn!("Action à la voix : correction non gardée ({})", error.message);
            }
        }
    }
    let read_text = {
        let mut pill = super::super::pill();
        pill.decided = None;
        pill.unseen = None;
        let awaits = pill.screen().is_some_and(|screen| screen.question.awaits());
        if awaits || !laya().action_is_short(text) || pill.takes_order(text, super::super::ties::speaking()) || pill.read_by_rules(text) {
            return None;
        }
        laya().action_text(text, &pill.situation())
    };
    let action = laya().read_action(state, &read_text).await;
    let mut pill = super::super::pill();
    let order = action.and_then(|action| of_action(action, text, &pill.voices)).filter(|order| pill.applies(order, super::super::ties::speaking()));
    match &order {
        Some(order) => {
            pill.decided = Some((text.to_string(), order.clone()));
            pill.acted_read = Some(read_text);
        }
        // L’agent la lit : s’il en fait un geste, ce sera un exemple.
        None => pill.unseen = Some(read_text),
    }
    order
}

/// La pastille apprend les noms des voix, pour lire « avec ma voix » sans attendre.
pub(in crate::pill) fn learn_voices(state: &AppState) {
    if let Ok(voices) = crate::kernel::blocking::run(|| state.port::<dyn library::Voices>().library(state)) {
        super::super::pill().voices = voices;
    }
}
