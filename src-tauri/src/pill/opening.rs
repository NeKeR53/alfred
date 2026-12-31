//! De l’ouverture d’un contenu à son dessin (AP-133). Un contenu ouvert n’est lu qu’une fois dessiné par la page
//! (`pill.drawn`). Jusque-là, ses annonces sont gardées ici : elles reviennent si la vue se ferme avant.
//!
//! La page n’a rien pu montrer (`pill.undrawn`, silence, page arrêtée par le système) : la vue se ferme, le contenu attend
//! dans la pile et Alfred dit pourquoi. Un fond flou vide ne reste jamais à l’écran.

use super::adapters::journal;
use super::kept::{Exit, Seen};
use super::{contents, Phase, Pill, Question, Report};
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

/// Un contenu ouvert, et ses cartes tant que la vue reste.
#[derive(Debug)]
pub(super) struct Opening {
    pub(super) question: Question,
    /// Ses annonces, sorties de la pile à l’ouverture.
    pub(super) news: Vec<Report>,
    /// Ses cartes sorties d’« à retrouver » (AP-167).
    pub(super) kept: Vec<Seen>,
    pub(super) drawn: bool,
}

/// La carte d’un contenu qui attend.
pub(super) fn report_of(question: &Question) -> Report {
    let agent = (question.agent != "Alfred").then(|| {
        let id = question.conversation.strip_prefix(super::tell::AGENT_TARGET).unwrap_or(&question.agent);
        super::activities::Worker { id: id.to_string(), name: question.agent.clone(), icon: None }
    });
    let body = question.items.first().and_then(|item| item.show.as_ref()).map(|show| super::shown_text(&show.body)).unwrap_or_default();
    let mut report = Report { title: Some(question.question.clone()), agent, content: Some(question.id.clone()), asked_to_see: true, ..Report::of(&question.conversation, &body) };
    report.stamp.at = question.asked_at;
    report
}

fn unshown_text() -> String {
    crate::kernel::i18n::tr("Je n’ai pas réussi à afficher ce contenu. Il reste dans vos notifications.")
}

impl Pill {
    /// Le contenu s’ouvre : ses cartes quittent la pile, sans être lues.
    pub(super) fn begins(&mut self, question: &Question) {
        let (mut news, mut kept, mut drawn) = (Vec::new(), Vec::new(), false);
        match self.opening.take() {
            Some(same) if same.question.id == question.id => (news, kept, drawn) = (same.news, same.kept, same.drawn),
            other => {
                self.opening = other;
                self.leave_view(Exit::Closed);
            }
        }
        news.extend(self.take_announcements(&question.id));
        kept.extend(self.take_later_content(&question.id));
        self.opening = Some(Opening { question: question.clone(), news, kept, drawn });
    }

    /// La page a dessiné ce contenu : il est lu. `true` : il ne l’était pas encore. Ses cartes restent jusqu’à la
    /// fermeture.
    pub(super) fn drawn(&mut self, content: &str) -> bool {
        let Some(opening) = self.opening.as_mut().filter(|opening| opening.question.id == content && !opening.drawn) else { return false };
        opening.drawn = true;
        let news = opening.news.clone();
        self.announcements_read(content, news);
        true
    }

    /// Après chaque changement : une vue fermée rend ses cartes (AP-167).
    pub(super) fn follow_opening(&mut self) {
        let shown = self.preview.as_ref().map(|(question, _)| question.as_str());
        if self.opened_aloud.as_deref() != shown {
            self.opened_aloud = None;
        }
        if self.opening.as_ref().is_some_and(|opening| Some(opening.question.id.as_str()) != shown) {
            self.leave_view(Exit::Closed);
        }
    }

    /// Des mots dits, pas tapés : ce qu’ils ouvrent en grand est attendu à la voix (AP-134).
    pub(super) fn route_aloud(&mut self, text: &str, heard: Option<&super::Heard>) -> super::Effect {
        let before = self.preview.clone();
        let effect = self.route_heard(text, heard);
        if self.preview != before {
            self.opened_aloud = self.preview.as_ref().map(|(question, _)| question.clone());
        }
        effect
    }

    /// La raison à dire à voix haute : la vue a été demandée à la voix.
    fn failure_aloud(&self) -> Option<String> {
        let shown = self.preview.as_ref().map(|(question, _)| question)?;
        (self.opened_aloud.as_ref() == Some(shown)).then(unshown_text)
    }

    /// La page n’a rien pu montrer : la vue se ferme et Alfred le dit. Le contenu attend dans la pile, même s’il était déjà
    /// lu. `false` : la vue était déjà fermée.
    pub(super) fn unshown(&mut self) -> bool {
        let question = self.preview.as_ref().and_then(|(id, _)| self.question(id).ok()).cloned();
        if self.preview.is_none() && self.meeting.is_none() {
            return false;
        }
        let message = if self.preview.is_some() {
            unshown_text()
        } else {
            crate::kernel::i18n::tr("Je n’ai pas réussi à afficher la réunion en grand.")
        };
        self.fold_stack();
        self.close_preview();
        // Déjà lu ou non, le contenu attend dans la pile.
        self.leave_view(Exit::Waits);
        if self.meeting.take().is_some() {
            self.leaves_meeting();
        }
        self.follow_opening();
        if let Some(question) = question.as_ref().filter(|question| question.is_announced()) {
            if !self.news().iter().any(|report| report.content.as_ref() == Some(&question.id)) {
                self.keep(Phase::Report { report: report_of(question) });
            }
            if let Some(known) = self.contents.iter_mut().find(|known| known.question.id == question.id) {
                known.changed();
            }
        }
        let failed = Phase::Failed { message, conversation: question.map(|question| question.conversation) };
        // Une dictée, une saisie ou une conversation continue : la raison attend dans la pile.
        if self.is_taken() {
            self.keep(failed);
        } else {
            let before = std::mem::replace(&mut self.phase, failed);
            self.keep(before);
        }
        self.opened = false;
        true
    }
}

/// La page vient de dessiner `content`.
pub(super) fn seen(state: &AppState, content: &str) -> AppResult<()> {
    if !super::pill().drawn(content) {
        return Ok(());
    }
    contents::save_later();
    // Rouvert depuis la cloche après un redémarrage, il n’est que dans la base.
    crate::kernel::blocking::run(|| contents::read_in_base(state, content))
}

/// La page n’a rien montré. `cause` : des mots d’Alfred ; `place` : un lieu du code, dit par la page.
pub(crate) fn failed(cause: &'static str, place: &str) {
    journal::view_failed(cause, place);
    log::error!("Grande vue vide : {cause}");
    let (closed, phrase) = {
        let mut pill = super::pill();
        let phrase = pill.failure_aloud();
        (pill.unshown(), phrase)
    };
    let Some(state) = super::shared().filter(|_| closed) else { return };
    super::publish(&state, false);
    if let Some(phrase) = phrase {
        super::tell::say_later(state, phrase, Default::default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = "Une ligne.\nUne autre.";

    fn told(pill: &mut Pill, title: &str) -> Question {
        let id = pill.announce_text("agent:mails", Some("Mails"), title, BODY).unwrap();
        pill.told(Report { title: Some(title.into()), content: Some(id.clone()), asked_to_see: true, ..Report::of("agent:mails", BODY) });
        pill.shelve();
        pill.contents.iter().find(|known| known.question.id == id).unwrap().question.clone()
    }

    fn cards(pill: &Pill) -> Vec<Option<String>> {
        pill.news().into_iter().map(|report| report.content.clone()).collect()
    }

    /// Un contenu ouvert n’est lu qu’une fois dessiné. Fermé avant, il attend toujours.
    #[test]
    fn a_content_is_read_only_once_drawn() {
        let mut pill = Pill::default();
        let question = told(&mut pill, "Mail de Paul");
        let id = question.id.clone();
        pill.press();
        pill.open_content(question);
        pill.follow_opening();
        assert!(!pill.contents[0].is_read() && cards(&pill).is_empty(), "ouvert, pas encore lu");
        assert!(!pill.drawn("content:autre") && pill.drawn(&id) && !pill.drawn(&id), "une fois");
        pill.close_preview();
        pill.follow_opening();
        assert!(pill.contents[0].is_read() && cards(&pill).is_empty());
        let mut pill = Pill::default();
        let question = told(&mut pill, "Mail de Paul");
        let id = question.id.clone();
        pill.open_content(question);
        pill.close_preview();
        pill.follow_opening();
        assert!(!pill.contents[0].is_read());
        assert_eq!(cards(&pill), [Some(id)]);
    }

    /// Un contenu ouvert devant un autre pas encore dessiné : le premier attend de nouveau.
    #[test]
    fn another_content_opened_first_gives_the_news_back() {
        let mut pill = Pill::default();
        let (one, two) = (told(&mut pill, "Un"), told(&mut pill, "Deux"));
        let (first, second) = (one.id.clone(), two.id.clone());
        pill.open_content(one);
        pill.open_content(two);
        pill.follow_opening();
        assert_eq!(cards(&pill), [Some(first)]);
        assert!(pill.drawn(&second));
    }

    /// La page échoue, avant ou après le dessin : la vue se ferme, Alfred dit pourquoi, le contenu attend, non lu.
    #[test]
    fn a_view_that_shows_nothing_closes_and_says_why() {
        for (was_drawn, from_stack) in [(false, false), (false, true), (true, false), (true, true)] {
            let mut pill = Pill::default();
            told(&mut pill, "Mail de Claire");
            let question = told(&mut pill, "Mail de Paul");
            let id = question.id.clone();
            if from_stack {
                pill.press();
            }
            pill.open_content(question);
            if was_drawn {
                pill.drawn(&id);
            }
            assert!(pill.unshown());
            assert!(!pill.windows().1, "plus de fond flou");
            assert!(matches!(&pill.phase, Phase::Failed { message, .. } if message.contains("afficher ce contenu")));
            assert_eq!(cards(&pill).iter().filter(|content| content.as_ref() == Some(&id)).count(), 1);
            assert!(pill.contents.iter().all(|known| !known.is_read()));
            assert!(pill.queue.is_empty() && !pill.unshown(), "dit une fois");
        }
    }

    /// Ouvert par des mots dits, l’échec se dit. Ouvert au clavier ou d’un clic, il se lit (AP-134).
    #[test]
    fn a_failed_view_is_said_only_when_asked_aloud() {
        for aloud in [true, false] {
            let mut pill = Pill::default();
            let question = told(&mut pill, "Mail de Paul");
            if aloud {
                pill.route_aloud("ouvre le mail de Paul", None);
            } else {
                pill.route_heard("ouvre le mail de Paul", None);
            }
            pill.follow_opening();
            assert_eq!(pill.preview.as_ref().map(|(id, _)| id), Some(&question.id));
            assert_eq!(pill.failure_aloud().is_some(), aloud);
            assert!(pill.unshown());
            assert_eq!(pill.failure_aloud(), None, "dit une fois");
            // Rouvert d’un clic : il se lit.
            pill.open_content(question);
            pill.follow_opening();
            assert_eq!(pill.failure_aloud(), None);
        }
    }

    /// Une question qui attend une réponse reste, et une dictée en cours n’est pas coupée.
    #[test]
    fn a_question_stays_and_a_dictation_goes_on() {
        let mut pill = Pill::default();
        let args = serde_json::json!({ "question": "Je l’envoie ?", "items": [{ "title": "Réponse", "show": { "label": "Réponse", "body": "D’accord." } }] });
        let asked = super::super::questions::parse(&args, "c1", "Mails", 1).unwrap();
        pill.enqueue(asked.clone()).unwrap();
        pill.show(&asked.id, "1").unwrap();
        pill.phase = Phase::Listening;
        assert!(pill.unshown());
        assert_eq!((pill.phase.clone(), pill.question(&asked.id).is_ok()), (Phase::Listening, true));
        assert!(pill.unread.back().is_some_and(|report| report.failed));
    }
}
