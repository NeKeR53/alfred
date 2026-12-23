//! L’écoute d’une réunion se dit dans la pastille, sans que l’utilisateur la cherche : « J’ouvre le micro » dès la
//! demande, puis « J’écoute la réunion », ou « L’écoute n’a pas démarré ». Avant, seule l’icône changeait ; l’activité
//! ne se lisait qu’au survol, et une écoute annoncée par Alfred ne se voyait pas.
//!
//! La phrase paraît même pendant qu’Alfred réfléchit : un tour qui ne finit pas ne la cache pas. Elle laisse la place à
//! une dictée, une question ou une réponse, puis revient si elle n’a pas été lue. Une panne garde sa raison dans l’icône.

use std::sync::Arc;

use super::{Phase, Pill, Report};
use crate::state::AppState;

/// Ce que la pastille dit d’une écoute.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Note {
    meeting: String,
    text: String,
    /// Le micro s’ouvre encore : la phrase reste jusqu’à la suite.
    opening: bool,
    /// Déjà lue, ou fermée.
    told: bool,
    /// La panne, à relire d’un clic sur l’icône.
    failure: Option<Report>,
}

impl Pill {
    /// La phrase à montrer, si rien d’autre ne parle.
    pub(super) fn hearing(&self) -> Option<&Note> {
        let free = matches!(self.phase, Phase::Closed | Phase::Thinking) && self.shown().is_none() && self.done.is_none();
        self.hearing.as_ref().filter(|note| free && !note.told)
    }

    /// Ses mots, pour la fenêtre.
    pub(super) fn hearing_text(&self) -> Option<String> {
        self.hearing().map(|note| note.text.clone())
    }

    /// Elle a été vue assez longtemps : elle peut s’en aller. Pas pendant l’ouverture du micro.
    pub(super) fn hearing_passes(&self) -> bool {
        self.hearing().is_some_and(|note| !note.opening)
    }

    /// La phrase est lue : une panne attend dans l’icône avec sa raison.
    pub(super) fn heard(&mut self) {
        let Some(note) = self.hearing.as_mut() else { return };
        note.told = true;
        if let Some(report) = note.failure.take() {
            self.keep(Phase::Report { report });
        }
    }

    fn hears(&mut self, meeting: &str, text: String, opening: bool) {
        self.hearing = Some(Note { meeting: meeting.to_string(), text, opening, told: false, failure: None });
    }

    fn hears_no_more(&mut self, meeting: &str) -> bool {
        self.hearing.take_if(|note| note.meeting == meeting && note.failure.is_none()).is_some()
    }

    fn cannot_hear(&mut self, text: String, report: Report) {
        self.hearing = Some(Note { meeting: String::new(), text, opening: false, told: false, failure: Some(report) });
    }
}

/// Dit `text` tout de suite. `opening` : jusqu’à la suite ; sinon, le temps de le lire.
pub(super) fn say(state: &AppState, meeting: &str, text: String, opening: bool) {
    super::pill().hears(meeting, text, opening);
    show(state);
}

/// L’écoute est finie : il n’y a plus rien à en dire.
pub(super) fn end(state: &AppState, meeting: &str) {
    if super::pill().hears_no_more(meeting) {
        show(state);
    }
}

/// L’écoute demandée dans `conversation` n’a pas démarré : la pastille le dit, l’icône garde `reason`, la cloche aussi.
pub fn failed(state: &Arc<AppState>, conversation: &str, reason: &str) {
    let title = crate::i18n::tr("L’écoute n’a pas démarré");
    super::tell::ring(state, conversation, None, &title, Some(reason), true, "Alfred");
    let report = Report {
        conversation: conversation.to_string(),
        title: Some(title.clone()),
        text: reason.to_string(),
        agent: None,
        failed: true,
        asks: false,
        content: None,
    };
    super::pill().cannot_hear(title, report);
    show(state);
}

fn show(state: &AppState) {
    if let Some(shared) = super::shared().filter(|shared| std::ptr::eq(Arc::as_ptr(shared), state)) {
        super::publish(&shared, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(pill: &Pill) -> Option<String> {
        serde_json::to_value(pill.view("")).unwrap()["hearing"].as_str().map(str::to_string)
    }

    fn report() -> Report {
        Report { conversation: "c1".into(), title: Some("L’écoute n’a pas démarré".into()), text: "aucun micro".into(), agent: None, failed: true, asks: false, content: None }
    }

    /// Alfred réfléchit encore (son tour peut ne jamais finir) : l’écoute se voit quand même, sans survol.
    #[test]
    fn listening_shows_by_itself_even_while_alfred_thinks() {
        let mut pill = Pill::default();
        pill.route("écoute la réunion");
        assert_eq!(pill.windows(), (false, false), "seule l’icône tourne");
        pill.hears("m1", "J’ouvre le micro".into(), true);
        assert_eq!(text(&pill).as_deref(), Some("J’ouvre le micro"));
        assert_eq!(pill.windows(), (true, false));
        assert!(pill.passing().is_none(), "elle reste jusqu’à la suite");
        pill.hears("m1", "J’écoute la réunion".into(), false);
        assert_eq!(text(&pill).as_deref(), Some("J’écoute la réunion"));
        let (what, _) = pill.passing().expect("elle s’en va seule");
        pill.pass(what);
        assert_eq!((text(&pill), pill.windows()), (None, (false, false)));
        assert_eq!(pill.phase, Phase::Thinking, "la demande en cours continue");
    }

    /// Une dictée prend la place ; la phrase pas encore lue revient ensuite. L’écoute finie n’a plus rien à dire.
    #[test]
    fn it_gives_way_and_comes_back_unread() {
        let mut pill = Pill::default();
        pill.hears("m1", "J’écoute la réunion".into(), false);
        pill.start_listening();
        assert_eq!(text(&pill), None);
        pill.phase = Phase::Closed;
        assert!(text(&pill).is_some());
        assert!(!pill.hears_no_more("m2") && pill.hears_no_more("m1"));
        assert_eq!(text(&pill), None);
    }

    /// La panne se dit, sa raison attend dans l’icône, et une nouvelle demande repart.
    #[test]
    fn a_failure_is_told_and_its_reason_waits_in_the_icon() {
        let mut pill = Pill::default();
        pill.route("écoute la réunion");
        pill.hears("m1", "J’ouvre le micro".into(), true);
        pill.cannot_hear("L’écoute n’a pas démarré".into(), report());
        assert!(!pill.hears_no_more("m1"), "la fin de l’ouverture n’efface pas la panne");
        assert_eq!(text(&pill).as_deref(), Some("L’écoute n’a pas démarré"));
        let (what, _) = pill.passing().unwrap();
        pill.pass(what);
        assert!(matches!(pill.unread.back(), Some(Phase::Report { report }) if report.failed && report.text == "aucun micro"));
        pill.hears("m2", "J’ouvre le micro".into(), true);
        assert_eq!(text(&pill).as_deref(), Some("J’ouvre le micro"));
        // Échap ferme la phrase ; la suite se redit.
        pill.dismiss();
        assert_eq!(text(&pill), None);
        pill.hears("m2", "J’écoute la réunion".into(), false);
        assert!(text(&pill).is_some());
    }
}
