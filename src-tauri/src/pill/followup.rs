//! La suite d’une réunion finie, dans la pastille (AP-147) : la phrase dite à la fin, la carte à cocher, et l’envoi des
//! demandes que `meetings` en tire.

use std::sync::Arc;

use serde_json::Value;

use super::{pill, pill_context, publish, questions, send_routed, send_to_alfred, tell, FreeRequest, Report};
use crate::kernel::error::AppResult;
use crate::ai::api::Routed;
#[cfg(test)]
use crate::meetings::api;
use crate::meetings::api::{Followups, Ready, Recording};
use crate::kernel::state::AppState;

/// Une information : une phrase, et un clic ouvre la réunion.
fn inform(state: &AppState, id: &str, phrase: &str) {
    let wanted = state.port::<dyn Recording>().recording();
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
        inform(state, id, &crate::kernel::i18n::tr("La suite n’a pas pu être préparée."));
    } else if ready.proposals > 0 {
        offer(state, id);
    } else {
        withdraw(state, id);
    }
}

fn card_of(state: &AppState, id: &str) -> Option<Report> {
    let view = state.port::<dyn Followups>().card(state, id)?;
    let target = format!("{}{id}", tell::MEETING_TARGET);
    let title = Some(view.title.clone());
    Some(Report { title, suite: Some(Box::new(view)), ..Report::of(&target, &crate::kernel::i18n::tr("Je m’en occupe ?")) })
}

/// La carte attend son tour : ni appel, ni écoute, ni dictée.
fn offer(state: &AppState, id: &str) {
    let card = crate::kernel::blocking::run(|| card_of(state, id));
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
pub(super) fn withdraw(state: &AppState, id: &str) {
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
    if let Err(error) = state.port::<dyn Followups>().take(state, id, &[]) {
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

pub(crate) async fn mail(state: &Arc<AppState>, id: String) -> AppResult<Value> {
    state.port::<dyn Followups>().mail(state, id).await
}

pub(crate) async fn accept(state: &Arc<AppState>, id: String, checked: Vec<String>) -> AppResult<Value> {
    state.port::<dyn Followups>().accept(state, id, checked).await
}

/// La demande que `meetings` tire d’une suite : à l’agent que l’aiguilleur a choisi, sinon à Alfred.
pub(super) async fn request(state: Arc<AppState>, text: String, passage: Vec<Value>, routed: Option<Routed>) -> bool {
    let contexts: Vec<Value> = [pill_context()].into_iter().chain(passage).collect();
    // Une génération passée : la barre garde sa phrase, la réponse paraît comme une nouvelle.
    let generation = pill().generation.wrapping_sub(1);
    let said = questions::Said { words: Some(text.clone()), mockup: None };
    let by = routed.as_ref().map(Routed::by);
    let (request, target) = match routed {
        Some(routed) => (Some(routed.request), routed.target),
        None => (None, None),
    };
    match (request, target, by) {
        (Some(request), Some(target), Some(by)) => send_routed(&state, generation, request, text, contexts, said, target, by).await,
        (request, _, _) => {
            let request = request.map(|id| FreeRequest { id, rerouted: None });
            send_to_alfred(&state, generation, None, text, None, contexts, said, request).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Elle attend la fin d’un appel, ne se dit pas dans la barre, compte 1, et la croix la note écartée.
    #[test]
    fn the_card_waits_for_the_call_counts_once_and_closing_dismisses() {
        let row = |id: &str| api::Row { id: id.into(), text: "Faire".into(), detail: String::new(), time: None, lines: Vec::new(), checked: true };
        let view = api::View {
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
}
