//! Un tour s’annonce une seule fois (AP-161). Deux chemins peuvent le raconter : la réponse d’une demande de la
//! pastille, que le cœur attend, et `pill.report`, quand la coquille voit finir un tour que l’utilisateur ne regarde
//! pas. La clé est le tour (conversation, identifiant), jamais son texte ni son sujet. Le premier chemin annonce ; le
//! second complète seulement : attendu par l’utilisateur, sujet et demande qui manquaient. Il en va de même à voix haute.
//! Sans identifiant (ancien appel, suite d’une fin déjà reçue), rien n’est retenu.


use super::activities::Worker;
use std::collections::VecDeque;
use super::subject::Reminder;
use super::{written, Phase, Pill, Report, pill};

/// Tours retenus : bien plus que ce qui peut finir entre les deux chemins.
const KEPT: usize = 256;

fn holds(list: &VecDeque<(String, String)>, conversation: &str, turn: &str) -> bool {
    list.iter().any(|(known, id)| known == conversation && id == turn)
}

fn remember(list: &mut VecDeque<(String, String)>, conversation: &str, turn: &str) {
    list.push_back((conversation.to_string(), turn.to_string()));
    if list.len() > KEPT {
        list.pop_front();
    }
}

/// Complète la nouvelle de ce tour, seule ou réunie à d’autres. `true` : elle la porte.
fn complete(report: &mut Report, conversation: &str, turn: &str, wanted: bool, reminder: Option<&Reminder>) -> bool {
    let mine = report.conversation == conversation && report.turn.as_deref() == Some(turn);
    if mine {
        match (&mut report.reminder, reminder) {
            (Some(known), Some(reminder)) if known.request.is_none() => known.request.clone_from(&reminder.request),
            (None, Some(reminder)) => report.reminder = Some(reminder.clone()),
            _ => {}
        }
    }
    let mut held = mine;
    for member in &mut report.members {
        held |= complete(member, conversation, turn, wanted, reminder);
    }
    report.wanted |= wanted && held;
    held
}

impl Pill {
    /// Annonce ce tour par `announce`, sauf s’il l’est déjà. `answering` : la demande de la pastille qui l’attend.
    /// `announce` rend `false` quand il n’a rien annoncé : l’autre chemin peut encore le faire.
    fn once(&mut self, conversation: &str, turn: Option<&str>, answering: Option<u64>, reminder: Option<Reminder>, announce: impl FnOnce(&mut Pill, Option<Reminder>) -> bool) -> bool {
        let Some(turn) = turn else { return announce(self, reminder) };
        if holds(&self.turns.told, conversation, turn) {
            let shown = match &mut self.phase {
                Phase::Report { report } => Some(report),
                _ => None,
            };
            let later = self.later.iter_mut().map(|seen| &mut seen.report);
            for report in shown.into_iter().chain(&mut self.reports).chain(&mut self.unread).chain(later) {
                complete(report, conversation, turn, answering.is_some(), reminder.as_ref());
            }
            self.recall(conversation, reminder.as_ref());
            // La demande a sa réponse : la pastille ne réfléchit plus, et ce qui attend peut paraître.
            if answering.is_some_and(|generation| self.waits_for(generation)) {
                self.hand_over();
            }
            return true;
        }
        self.turns.announcing = Some(turn.to_string());
        self.closing_loop = self.is_settled(turn);
        let told = announce(self, reminder);
        (self.turns.announcing, self.closing_loop) = (None, false);
        if told {
            remember(&mut self.turns.told, conversation, turn);
        }
        told
    }

    /// La réponse d’une demande de la pastille. `from` : l’agent qui répond, si ce n’est pas Alfred.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn answered(&mut self, generation: u64, turn: Option<&str>, conversation: &str, from: Option<(&str, &str)>, text: &str, started: i64, reminder: Option<Reminder>) {
        self.once(conversation, turn, Some(generation), reminder, |pill, reminder| match from {
            Some((agent, name)) => pill.reported(conversation, agent, name, text, started, reminder),
            None => pill.replied(generation, conversation, text, started, reminder),
        });
    }

    /// Le tour d’une demande de la pastille a échoué.
    pub(super) fn broke(&mut self, generation: u64, turn: Option<&str>, conversation: &str, cause: &str) {
        self.once(conversation, turn, Some(generation), None, |pill, _| {
            let shown = generation == pill.generation;
            pill.failed(generation, None, cause, Some(conversation.to_string()));
            shown
        });
    }

    /// La coquille raconte un tour fini (`pill.report`). `true` : la pastille le dit, ou l’a déjà dit.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn worked(&mut self, turn: Option<&str>, conversation: &str, text: &str, since: i64, asks: bool, failed: bool, agent: Option<Worker>, reminder: Option<Reminder>) -> bool {
        // Un contenu montré pendant le travail parle pour sa fin. Une question et une panne se disent toujours.
        let mut shown = false;
        let told = self.once(conversation, turn, None, reminder, |pill, reminder| {
            shown = !asks && !failed && !written::asks(text) && pill.already_told(conversation, since, text);
            !shown && pill.report_by(conversation, text, asks, failed, agent, reminder)
        });
        told || shown
    }

    /// La nouvelle de ce tour ; sans tour annoncé, la dernière de la conversation. La cloche garde ainsi une ligne.
    pub(super) fn news_line(&self, conversation: &str, turn: Option<&str>) -> Option<String> {
        let turn = turn.filter(|turn| holds(&self.turns.told, conversation, turn));
        self.all_news()
            .filter(|report| report.conversation == conversation && turn.is_none_or(|turn| report.turn.as_deref() == Some(turn)))
            .max_by_key(|report| report.stamp.at)
            .map(|report| report.stamp.id.clone())
    }

    /// La question que cette conversation vient de poser dans sa réponse.
    pub(super) fn asked_line(&self, conversation: &str) -> Option<String> {
        let mine = self.queue.iter().filter(|question| question.from_reply && question.is_from(conversation));
        mine.max_by_key(|question| question.asked_at).map(|question| question.id.clone())
    }

    /// `true` la première fois que ce tour se dit à voix haute.
    pub(super) fn says_first(&mut self, conversation: &str, turn: Option<&str>) -> bool {
        let Some(turn) = turn else { return true };
        if holds(&self.turns.said, conversation, turn) {
            return false;
        }
        remember(&mut self.turns.said, conversation, turn);
        true
    }
}

/// Le numéro de la dernière nouvelle de cette conversation : sa ligne dans la cloche est la même (AP-130).
pub(crate) fn news_of(conversation: &str) -> Option<String> {
    pill().news_line(conversation, None)
}

/// La fin de ce tour ne se dit à voix haute qu’une fois (AP-161).
pub(crate) fn first_aloud(conversation: &str, turn: Option<&str>) -> bool {
    pill().says_first(conversation, turn)
}
