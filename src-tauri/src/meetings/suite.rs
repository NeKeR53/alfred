//! La suite d’une réunion finie : les actions cochées partent comme des demandes de l’utilisateur, et le compte rendu en
//! mail (AP-147). La pastille les envoie (`contracts::user::Exchanges`) et les montre (`MeetingScreen`).

use std::sync::Arc;

use serde_json::{json, Value};

use super::api::{MeetingScreen, report_context, Proposal};
use super::followup;
use crate::ai::api::{Routed, Routing};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::contracts::user::Exchanges;
use crate::kernel::state::AppState;

/// Au-delà, la phrase ne nomme plus les actions : elle les compte.
const MAX_NAMED: usize = 40;

fn say(state: &AppState, id: &str, phrase: &str) {
    state.port::<dyn MeetingScreen>().meeting_says(state, id, phrase);
}

/// « Envoyer à Camille » : un mail préparé par l’agent du métier, comme une demande de l’utilisateur.
pub(super) async fn mail(state: &Arc<AppState>, id: String) -> AppResult<Value> {
    let view = {
        let (state, id) = (state.clone(), id.clone());
        tokio::task::spawn_blocking(move || followup::card(&state, &id)).await.map_err(|_| AppError::new("Réunions indisponibles."))?
    };
    let Some(view) = view else { return Ok(json!({ "launched": 0 })) };
    let Some(person) = view.people.first() else { return Ok(json!({ "launched": 0 })) };
    let text = crate::kernel::i18n::tr(&format!("Prépare un mail à {person} avec le compte rendu de « {} ».", view.title));
    say(state, &id, &crate::kernel::i18n::tr("C’est lancé."));
    let report = report_context(&view);
    let state = state.clone();
    crate::kernel::blocking::spawn(async move {
        let routed = state.port::<dyn Routing>().route(&state, &text, None).await;
        state.port::<dyn Exchanges>().request_for_user(state.clone(), text, vec![report], Some(routed)).await;
    });
    Ok(json!({ "launched": 1 }))
}

/// « Train, devis et notaire : c’est lancé. »
fn launched(picked: &[Proposal]) -> String {
    let tags: Vec<&str> = picked.iter().map(|proposal| proposal.tag.as_str()).filter(|tag| !tag.is_empty()).collect();
    if tags.len() == picked.len() {
        if let Some((last, first)) = tags.split_last() {
            let list = if first.is_empty() { (*last).to_string() } else { format!("{} {} {last}", first.join(", "), crate::kernel::i18n::tr("et")) };
            if list.chars().count() <= MAX_NAMED {
                let mut letters = list.chars();
                let list: String = letters.next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default() + letters.as_str();
                return crate::kernel::i18n::tr(&format!("{list} : c’est lancé."));
            }
        }
    }
    match picked.len() {
        1 => crate::kernel::i18n::tr("C’est lancé."),
        count => crate::kernel::i18n::tr(&format!("{count} actions lancées.")),
    }
}

/// « Faire les 3 » (`checked` vide : la carte est fermée). Une proposition ne part qu’une fois.
pub(super) async fn accept(state: &Arc<AppState>, id: String, checked: Vec<String>) -> AppResult<Value> {
    let picked = {
        let (state, id) = (state.clone(), id.clone());
        tokio::task::spawn_blocking(move || followup::take(&state, &id, &checked)).await.map_err(|_| AppError::new("Réunions indisponibles."))??
    };
    state.port::<dyn MeetingScreen>().withdraw_follow_up(state, &id);
    let count = picked.len();
    if count > 0 {
        say(state, &id, &launched(&picked));
        let router = |state: Arc<AppState>, text: String| async move { state.port::<dyn Routing>().route(&state, &text, None).await };
        crate::kernel::blocking::spawn(dispatch(state.clone(), id, picked, router));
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

fn passage(state: &AppState, id: &str, proposals: &[Proposal]) -> Vec<Value> {
    let passage = crate::kernel::blocking::run(|| followup::context(state, id, proposals));
    passage.map_err(|error| log::warn!("Réunion {id} : passage non joint ({})", error.message)).into_iter().collect()
}

/// Chaque action part par l’aiguilleur à l’agent dont il est sûr ; les autres vont à Alfred en un seul message.
/// `route` : l’aiguilleur, qu’un essai remplace.
pub(super) async fn dispatch<Choice: std::future::Future<Output = Routed>>(state: Arc<AppState>, id: String, picked: Vec<Proposal>, route: impl Fn(Arc<AppState>, String) -> Choice) {
    let mut others = Vec::new();
    for proposal in picked {
        let text = asked(&proposal);
        let routed = route(state.clone(), text.clone()).await;
        if routed.target.is_none() {
            others.push((proposal, routed.request));
            continue;
        }
        let (state, id) = (state.clone(), id.clone());
        crate::kernel::blocking::spawn(async move {
            let contexts = passage(&state, &id, std::slice::from_ref(&proposal));
            let done = state.port::<dyn Exchanges>().request_for_user(state.clone(), text, contexts, Some(routed)).await;
            followup::finished(&state, &id, &proposal.id, done);
        });
    }
    if others.is_empty() {
        return;
    }
    // Un seul message ; seule une demande seule sert d’exemple à l’aiguilleur.
    let routed = match others.as_slice() {
        [(_, request)] => Some(Routed { request: request.clone(), target: None, follows: false }),
        _ => None,
    };
    let proposals: Vec<Proposal> = others.into_iter().map(|(proposal, _)| proposal).collect();
    let text = proposals.iter().map(asked).collect::<Vec<_>>().join("\n");
    let contexts = passage(&state, &id, &proposals);
    let done = state.port::<dyn Exchanges>().request_for_user(state.clone(), text, contexts, routed).await;
    for proposal in proposals {
        followup::finished(&state, &id, &proposal.id, done);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            state: super::super::api::Step::Accepted,
        };
        assert_eq!(launched(&[proposal("train"), proposal("devis"), proposal("notaire")]), "Train, devis et notaire : c’est lancé.");
        let long = [proposal("le train de jeudi"), proposal("le devis de mars"), proposal("le rendez-vous chez le notaire")];
        assert_eq!(launched(&long), "3 actions lancées.");
    }
}
