//! La suite d’une réunion finie, dans la pastille (AP-147) : la phrase dite à la fin, et les actions cochées qui partent
//! comme des demandes de l’utilisateur.

use std::sync::Arc;

use serde_json::{json, Value};

use super::{pill, pill_context, publish, questions, send_routed, send_to_alfred, tell, FreeRequest, Report};
use crate::error::{AppError, AppResult};
use crate::learned::pastille::Routed;
use crate::meetings::followup::{self, Proposal, Ready};
use crate::state::AppState;

/// Au-delà, la phrase ne nomme plus les actions : elle les compte.
const MAX_NAMED: usize = 40;

/// Une information : une phrase, et un clic ouvre la réunion.
fn inform(state: &AppState, id: &str, phrase: &str) {
    let wanted = crate::meetings::alfred::recording();
    let target = format!("{}{id}", tell::MEETING_TARGET);
    pill().told(Report { wanted, ..Report::of(&target, phrase) });
    publish(state, false);
}

/// À la fin de l’enregistrement : ce qui est gardé, avant toute analyse.
pub(crate) fn kept(state: &AppState, id: &str, phrase: &str) {
    inform(state, id, phrase);
}

/// La suite est prête : la carte s’il y a un choix à faire, une phrase en cas de panne, rien sinon.
pub(crate) fn ready(state: &Arc<AppState>, id: &str, ready: Ready) {
    if ready.failed {
        inform(state, id, &crate::i18n::tr("La suite n’a pas pu être préparée."));
    } else if ready.proposals > 0 {
        offer(state, id);
    } else {
        withdraw(state, id);
    }
}

fn card_of(state: &AppState, id: &str) -> Option<Report> {
    let view = followup::card(state, id)?;
    let target = format!("{}{id}", tell::MEETING_TARGET);
    let title = Some(view.title.clone());
    Some(Report { title, suite: Some(Box::new(view)), ..Report::of(&target, &crate::i18n::tr("Je m’en occupe ?")) })
}

/// La carte attend son tour : ni appel, ni écoute, ni dictée.
fn offer(state: &AppState, id: &str) {
    let card = crate::blocking::run(|| card_of(state, id));
    pill().drop_suite(id);
    if let Some(card) = card {
        pill().told(card);
    }
    publish(state, false);
}

/// Au lancement : la carte est de nouveau dans la pile, comptée, sans s’ouvrir.
pub(crate) fn restore(state: &AppState, id: &str) {
    let Some(card) = card_of(state, id) else { return };
    {
        let mut pill = pill();
        pill.drop_suite(id);
        pill.unread.push_back(Report { said: true, ..card });
    }
    publish(state, false);
}

/// Plus rien à choisir pour cette réunion.
fn withdraw(state: &AppState, id: &str) {
    if pill().drop_suite(id) {
        publish(state, false);
    }
}

/// Les cartes fermées depuis le dernier affichage : leurs propositions sont écartées pour de bon.
pub(super) fn dismiss_later(state: &AppState) {
    let closed = std::mem::take(&mut pill().stack.dismissed);
    if closed.is_empty() {
        return;
    }
    let Some(state) = super::shared() else {
        closed.iter().for_each(|id| dismiss(state, id));
        return;
    };
    drop(tauri::async_runtime::spawn_blocking(move || closed.iter().for_each(|id| dismiss(&state, id))));
}

fn dismiss(state: &AppState, id: &str) {
    if let Err(error) = followup::take(state, id, &[]) {
        log::warn!("Réunion {id} : carte fermée non notée ({})", error.message);
    }
}

impl super::Pill {
    /// Retire la carte « suite » de cette réunion, où qu’elle attende.
    fn drop_suite(&mut self, meeting: &str) -> bool {
        let of = |report: &Report| report.suite.as_ref().is_some_and(|suite| suite.meeting == meeting);
        let before = self.unread.len() + self.reports.len();
        self.unread.retain(|report| !of(report));
        self.reports.retain(|report| !of(report));
        let said = matches!(&self.phase, super::Phase::Report { report } if of(report));
        if said {
            self.phase = super::Phase::Closed;
        }
        let dropped = said || before != self.unread.len() + self.reports.len();
        if dropped {
            self.settle_stack();
        }
        dropped
    }
}

/// « Envoyer à Camille » : un mail préparé par l’agent du métier, comme une demande de l’utilisateur.
pub(crate) async fn mail(state: &Arc<AppState>, id: String) -> AppResult<Value> {
    let view = {
        let (state, id) = (state.clone(), id.clone());
        tokio::task::spawn_blocking(move || followup::card(&state, &id)).await.map_err(|_| AppError::new("Réunions indisponibles."))?
    };
    let Some(view) = view else { return Ok(json!({ "launched": 0 })) };
    let Some(person) = view.people.first() else { return Ok(json!({ "launched": 0 })) };
    let text = crate::i18n::tr(&format!("Prépare un mail à {person} avec le compte rendu de « {} ».", view.title));
    inform(state, &id, &crate::i18n::tr("C’est lancé."));
    let contexts = vec![pill_context(), followup::report_context(&view)];
    let state = state.clone();
    super::background(async move {
        let routed = crate::learned::pastille::route(&state, &text, None).await;
        let by = routed.by();
        let generation = pill().generation.wrapping_sub(1);
        match routed.target {
            Some(target) => {
                send_routed(&state, generation, routed.request, text.clone(), contexts, said(&text), target, by).await;
            }
            None => {
                let request = Some(FreeRequest { id: routed.request, rerouted: None });
                send_to_alfred(&state, generation, None, text.clone(), None, contexts, said(&text), request).await;
            }
        }
    });
    Ok(json!({ "launched": 1 }))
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
    withdraw(state, &id);
    let count = picked.len();
    if count > 0 {
        inform(state, &id, &launched(&picked));
        let router = |state: Arc<AppState>, text: String| async move { crate::learned::pastille::route(&state, &text, None).await };
        super::background(dispatch(state.clone(), id, picked, router));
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
/// `route` : l’aiguilleur, qu’un essai remplace.
pub(crate) async fn dispatch<Choice: std::future::Future<Output = Routed>>(state: Arc<AppState>, id: String, picked: Vec<Proposal>, route: impl Fn(Arc<AppState>, String) -> Choice) {
    let mut others = Vec::new();
    for proposal in picked {
        let text = asked(&proposal);
        let routed = route(state.clone(), text.clone()).await;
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

    /// Elle attend la fin d’un appel, ne se dit pas dans la barre, compte 1, et la croix la note écartée.
    #[test]
    fn the_card_waits_for_the_call_counts_once_and_closing_dismisses() {
        let row = |id: &str| followup::Row { id: id.into(), text: "Faire".into(), detail: String::new(), time: None, lines: Vec::new(), checked: true };
        let view = followup::View {
            meeting: "m1".into(),
            title: "Point".into(),
            created_at: None,
            duration_ms: 0,
            people: Vec::new(),
            summary: String::new(),
            decisions: Vec::new(),
            actions: Vec::new(),
            rows: vec![row("p1"), row("p2"), row("p3")],
        };
        let mut pill = crate::pill::Pill::default();
        let card = Report { suite: Some(Box::new(view)), ..Report::of("meeting:m1", "Je m’en occupe ?") };
        pill.told(card.clone());
        let now = std::time::Instant::now();
        assert!(!pill.let_news(false, false, now, &mut None) && pill.view("").stack.is_none());
        assert!(pill.let_news(true, false, now, &mut None));
        assert_eq!((pill.count(), pill.view("").stack.is_some(), pill.phase.clone()), (1, true, crate::pill::Phase::Closed));
        let id = pill.cards()[0].id().to_string();
        pill.close_card(&id);
        assert_eq!((pill.count(), pill.stack.dismissed.clone()), (0, vec!["m1".to_string()]));

        // Sa réunion effacée : la carte part avec elle.
        pill.unread.push_back(card);
        assert_eq!(pill.count(), 1);
        assert!(pill.forget_source("meeting:m1") && pill.count() == 0);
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
