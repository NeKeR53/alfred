//! À qui l’utilisateur est en train de parler (AP-127). « Réponds-lui que oui », « et l’autre ? » : une telle suite ne se
//! comprend qu’avec ce qui précède. Elle va à l’agent dont la réponse, la carte ou la question vient de s’afficher (ou
//! de se dire, dans la conversation vocale) ; sinon à Alfred, qui a le contexte.

use std::time::Instant;

use super::questions::Question;
use super::{other_leader, pill, tell, Pill, Report, FRESH};
use crate::learned::pastille::Target;
use crate::state::AppState;

/// La dernière conversation montrée, et quand.
#[derive(Debug, Clone)]
pub(super) struct Exchange {
    conversation: String,
    at: Instant,
}

impl Exchange {
    fn with(conversation: String) -> Self {
        Self { conversation, at: Instant::now() }
    }

    /// Des nouvelles de plusieurs agents, réunies, sont à Alfred (`news.rs`).
    pub(super) fn of_report(report: &Report) -> Self {
        Self::with(report.agent.as_ref().map_or_else(|| report.conversation.clone(), |agent| format!("{}{}", tell::AGENT_TARGET, agent.id)))
    }

    /// La carte d’un agent, ouverte dans la pile (AP-130).
    pub(super) fn of_agent(id: &str) -> Self {
        Self::with(format!("{}{id}", tell::AGENT_TARGET))
    }

    /// Une question d’Alfred sur une voix, ou d’une automatisation qui attend, n’est l’échange d’aucun agent.
    pub(super) fn of_question(question: &Question) -> Option<Self> {
        (question.own.is_none() && question.automation.is_none()).then(|| Self::with(question.conversation.clone()))
    }
}

impl Pill {
    /// La conversation qui vient de parler.
    fn speaking(&self) -> Option<String> {
        self.exchange.as_ref().filter(|exchange| exchange.at.elapsed() < FRESH).map(|exchange| exchange.conversation.clone())
    }
}

/// L’agent qui vient de parler ; rien si c’est Alfred, un worker, ou si l’échange est trop ancien.
pub(super) fn current(state: &AppState) -> Option<Target> {
    let conversation = pill().speaking()?;
    crate::blocking::run(|| {
        let (id, name) = other_leader(state, &conversation)?;
        crate::agent_roster::find(state, &id).ok().flatten().map(|_| Target { id, name })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pill::{activities::Worker, live, Phase};

    fn from(id: &str, text: &str) -> Report {
        let agent = Worker { id: id.into(), name: id.into(), icon: None };
        Report { agent: Some(agent), ..Report::of(&format!("fil-{id}"), text) }
    }

    #[test]
    fn the_last_one_shown_is_the_one_the_user_talks_to() {
        let mut pill = Pill::default();
        assert_eq!(pill.speaking(), None);
        pill.told(from("mails", "Paul a répondu."));
        assert_eq!(pill.speaking(), None, "pas encore montrée");
        assert!(pill.next_report());
        assert_eq!(pill.speaking().as_deref(), Some("agent:mails"));

        // Il dicte : la nouvelle s’efface, et c’est d’elle qu’il parle, même lue longtemps.
        let shown = Instant::now().checked_sub(FRESH * 2);
        if let (Some(exchange), Some(shown)) = (pill.exchange.as_mut(), shown) {
            exchange.at = shown;
        }
        pill.start_listening();
        assert_eq!(pill.speaking().as_deref(), Some("agent:mails"));

        // Alfred répond : la suite est pour lui.
        pill.phase = Phase::Thinking;
        pill.replied(pill.generation, "pastille", "Il fait beau.", 0, None);
        assert_eq!(pill.speaking(), None);
    }

    #[test]
    fn a_question_opens_an_exchange_and_an_old_one_ends() {
        let mut pill = Pill::default();
        let args = serde_json::json!({ "question": "Quel jour ?", "choices": ["Mardi", "Jeudi"] });
        pill.enqueue(crate::pill::questions::parse(&args, "agent:agenda", "Agenda", 1).unwrap()).unwrap();
        assert_eq!(pill.speaking().as_deref(), Some("agent:agenda"));
        let Some(old) = Instant::now().checked_sub(FRESH) else { return };
        pill.exchange.as_mut().unwrap().at = old;
        assert_eq!(pill.speaking(), None);
    }

    #[test]
    fn in_a_live_conversation_the_news_is_said_without_being_shown() {
        let mut pill = Pill { phase: Phase::Live { stage: live::Stage::Listening, text: None }, ..Pill::default() };
        pill.told(from("telegram", "Nadia a répondu."));
        assert_eq!(pill.speaking().as_deref(), Some("agent:telegram"));
    }

    #[test]
    fn news_of_several_agents_belong_to_alfred() {
        let mut pill = Pill::default();
        pill.told(from("mails", "Un mail"));
        pill.told(from("telegram", "Un message"));
        assert!(pill.next_report());
        assert_eq!(pill.speaking().as_deref(), Some("agent:alfred"));
    }
}
