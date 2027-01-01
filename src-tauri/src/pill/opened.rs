//! Ce qui a été ouvert en grand, ce qui en a été vu, et le compte rendu qu’il en reste.


use super::targets;
use super::{Question, Report};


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
        let id = question.conversation.strip_prefix(targets::AGENT_TARGET).unwrap_or(&question.agent);
        super::activities::Worker { id: id.to_string(), name: question.agent.clone(), icon: None }
    });
    let body = question.items.first().and_then(|item| item.show.as_ref()).map(|show| super::shown_text(&show.body)).unwrap_or_default();
    let mut report = Report { title: Some(question.question.clone()), agent, content: Some(question.id.clone()), asked_to_see: true, ..Report::of(&question.conversation, &body) };
    report.stamp.at = question.asked_at;
    report
}

pub(super) fn unshown_text() -> String {
    crate::kernel::i18n::tr("Je n’ai pas réussi à afficher ce contenu. Il reste dans vos notifications.")
}

/// Une carte « à retrouver ».
#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    pub report: Report,
    /// Son contenu a été montré : la carte le dit, et elle part seulement quand il l’écarte.
    pub opened: bool,
}

/// Comment la grande vue se ferme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Exit {
    /// ×, Échap, clic sur l’icône, un autre contenu.
    Closed,
    /// Un lien suivi, ou une page qui n’a rien montré : la carte attend de nouveau, comptée.
    Waits,
}
