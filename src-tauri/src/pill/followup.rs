//! La suite d’une réunion finie, dans la pastille (AP-147) : la phrase de la barre, et les actions cochées qui partent
//! comme des demandes de l’utilisateur.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::{pill, pill_context, publish, questions, send_routed, send_to_alfred, tell, FreeRequest, Phase, Pill};
use crate::error::{AppError, AppResult};
use crate::meetings::followup::{self, Proposal, Ready};
use crate::state::AppState;

/// Au-delà, la phrase ne nomme plus les actions : elle les compte.
const MAX_NAMED: usize = 40;
/// Une phrase attend au plus ce temps que la barre soit libre.
const WAITS_FOR_THE_BAR: u32 = 900;

impl Pill {
    /// Une phrase seule dans la barre, sans carte. `false` : la pastille est occupée (dictée, saisie, réunion, question).
    fn say_bar(&mut self, text: &str) -> bool {
        let free = self.phase == Phase::Closed
            && !self.transcribing
            && self.live_since.is_none()
            && self.meeting.is_none()
            && self.preview.is_none()
            && self.done.is_none()
            && self.shown().is_none();
        if free {
            self.generation += 1;
            self.phase = Phase::Reply { text: text.to_string(), reminder: None };
        }
        free
    }
}

async fn say(state: Arc<AppState>, text: String) {
    for _ in 0..WAITS_FOR_THE_BAR {
        if pill().say_bar(&text) {
            return publish(&state, false);
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// La phrase de la fin, quand il n’y a rien à choisir.
fn ready_text(ready: &Ready) -> Option<&'static str> {
    Some(match (ready.failed, ready.remembered, ready.conversation) {
        (true, _, true) => "Conversation gardée. La suite n’a pas pu être préparée.",
        (true, _, false) => "Réunion gardée. La suite n’a pas pu être préparée.",
        _ if ready.proposals > 0 => return None,
        (false, true, true) => "Conversation gardée en mémoire.",
        (false, true, false) => "Réunion gardée en mémoire.",
        (false, false, true) => "Conversation gardée.",
        (false, false, false) => "Réunion gardée.",
    })
}

/// La suite est prête. `open` : la page d’où la réunion a été lancée.
pub(crate) fn ready(state: &Arc<AppState>, id: &str, ready: Ready, open: Option<String>) {
    if let Some(text) = ready_text(&ready) {
        return super::background(say(state.clone(), crate::i18n::tr(text)));
    }
    if !ready.conversation {
        tell_ready(state, id, open);
    }
}

/// La réunion a une suite à proposer : la pastille le dit une fois, et la cloche le garde.
fn tell_ready(state: &Arc<AppState>, id: &str, open: Option<String>) {
    let meeting = state.app_db.lock().ok().and_then(|db| crate::meetings::store::get(&db, id).ok());
    let Some(meeting) = meeting else { return };
    let name = meeting["title"].as_str().unwrap_or_default();
    let title = crate::i18n::fr(format!("La réunion « {name} » est transcrite"));
    tell::tell(
        state,
        tell::Told { agent: crate::agent_roster::ALFRED, title: &crate::i18n::translate(&title), body: meeting["notice"].as_str(), open, bell: true, ..Default::default() },
    );
}

/// « Train, devis et notaire : c’est lancé. »
fn launched(picked: &[Proposal]) -> String {
    let tags: Vec<&str> = picked.iter().map(|proposal| proposal.tag.as_str()).filter(|tag| !tag.is_empty()).collect();
    if tags.len() == picked.len() {
        if let Some((last, first)) = tags.split_last() {
            let list = if first.is_empty() { (*last).to_string() } else { format!("{} {} {last}", first.join(", "), crate::i18n::tr("et")) };
            if list.chars().count() <= MAX_NAMED {
                let mut letters = list.chars();
                let list: String = letters.next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default() + letters.as_str();
                return crate::i18n::tr(&format!("{list} : c’est lancé."));
            }
        }
    }
    match picked.len() {
        1 => crate::i18n::tr("C’est lancé."),
        count => crate::i18n::tr(&format!("{count} actions lancées.")),
    }
}

/// « Faire les 3 » (`checked` vide : la carte est fermée). Une proposition ne part qu’une fois.
pub(crate) async fn accept(state: &Arc<AppState>, id: String, checked: Vec<String>) -> AppResult<Value> {
    let picked = {
        let (state, id) = (state.clone(), id.clone());
        tokio::task::spawn_blocking(move || followup::take(&state, &id, &checked)).await.map_err(|_| AppError::new("Réunions indisponibles."))??
    };
    let count = picked.len();
    if count > 0 {
        super::background(say(state.clone(), launched(&picked)));
        super::background(dispatch(state.clone(), id, picked));
    }
    Ok(json!({ "launched": count }))
}

/// Ce que la proposition demande, avec ses mots.
fn asked(proposal: &Proposal) -> String {
    if proposal.detail.is_empty() {
        proposal.text.clone()
    } else {
        format!("{} ({})", proposal.text, proposal.detail)
    }
}

fn said(text: &str) -> questions::Said {
    questions::Said { words: Some(text.to_string()), mockup: None }
}

fn contexts(state: &AppState, id: &str, proposals: &[Proposal]) -> Vec<Value> {
    let passage = crate::blocking::run(|| followup::context(state, id, proposals));
    let passage = passage.map_err(|error| log::warn!("Réunion {id} : passage non joint ({})", error.message));
    [pill_context()].into_iter().chain(passage).collect()
}

/// Chaque action part par l’aiguilleur à l’agent dont il est sûr ; les autres vont à Alfred en un seul message.
async fn dispatch(state: Arc<AppState>, id: String, picked: Vec<Proposal>) {
    let mut others = Vec::new();
    for proposal in picked {
        let text = asked(&proposal);
        let routed = crate::learned::pastille::route(&state, &text, None).await;
        let by = routed.by();
        let Some(target) = routed.target else {
            others.push((proposal, routed.request));
            continue;
        };
        let (state, id) = (state.clone(), id.clone());
        super::background(async move {
            let contexts = contexts(&state, &id, std::slice::from_ref(&proposal));
            // Une génération passée : la barre garde sa phrase, la réponse paraît comme une nouvelle.
            let generation = pill().generation.wrapping_sub(1);
            let done = send_routed(&state, generation, routed.request, text.clone(), contexts, said(&text), target, by).await;
            followup::finished(&state, &id, &proposal.id, done);
        });
    }
    if others.is_empty() {
        return;
    }
    // Un seul message ; seule une demande seule sert d’exemple à l’aiguilleur.
    let request = match others.as_slice() {
        [(_, request)] => Some(FreeRequest { id: request.clone(), rerouted: None }),
        _ => None,
    };
    let proposals: Vec<Proposal> = others.into_iter().map(|(proposal, _)| proposal).collect();
    let text = proposals.iter().map(asked).collect::<Vec<_>>().join("\n");
    let contexts = contexts(&state, &id, &proposals);
    let generation = pill().generation.wrapping_sub(1);
    let done = send_to_alfred(&state, generation, None, text.clone(), None, contexts, said(&text), request).await;
    for proposal in proposals {
        followup::finished(&state, &id, &proposal.id, done);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready(proposals: usize, failed: bool, remembered: bool, conversation: bool) -> Option<&'static str> {
        ready_text(&Ready { conversation, proposals, failed, remembered })
    }

    #[test]
    fn the_bar_tells_the_truth_and_stays_silent_when_there_is_a_choice() {
        assert_eq!(ready(0, false, true, true), Some("Conversation gardée en mémoire."));
        assert_eq!(ready(0, false, false, false), Some("Réunion gardée."));
        assert_eq!(ready(0, true, true, true), Some("Conversation gardée. La suite n’a pas pu être préparée."));
        assert_eq!(ready(2, false, true, true), None);
    }

    #[test]
    fn launched_actions_are_named_when_it_stays_short() {
        let proposal = |tag: &str| Proposal {
            id: tag.into(),
            text: "Faire".into(),
            detail: String::new(),
            tag: tag.into(),
            at: None,
            sure: true,
            outward: false,
            state: followup::Step::Accepted,
        };
        assert_eq!(launched(&[proposal("train"), proposal("devis"), proposal("notaire")]), "Train, devis et notaire : c’est lancé.");
        let long = [proposal("le train de jeudi"), proposal("le devis de mars"), proposal("le rendez-vous chez le notaire")];
        assert_eq!(launched(&long), "3 actions lancées.");
    }
}
