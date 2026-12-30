//! Ce qu’une question répondue entraîne ne se garde pas (AP-182). Son résultat réussi s’annonce comme avant, puis
//! n’entre ni dans « à retrouver », ni dans la cloche : il reste dans la conversation.
//!
//! Le lien est une lignée, jamais des mots ni une fenêtre de temps : le tour qui a posé la question, le tour qui reçoit
//! la réponse, puis les missions confiées pendant ces tours (`asked_in`) et leurs retours (`task:<mission>:…`), sans
//! limite de générations. Sans lien sûr, la carte reste.

use std::collections::{HashSet, VecDeque};

use super::questions::Question;
use super::{pill, Phase, Pill, Report};
use crate::kernel::state::AppState;

/// Les marques gardées d’un lancement à l’autre : une suite peut arriver après un redémarrage.
pub(super) const SETTING: &str = "pill.settled";
const KEPT: usize = 256;
/// Missions remontées au plus, pour un tour.
const DEPTH: usize = 16;
/// Mission relancée depuis un tour réglé, ou depuis un autre : elle ne suit plus le tour qui l’a créée.
const MISSION: &str = "mission:";
const ASKED_AGAIN: &str = "nouvelle:";

#[derive(Debug, Default)]
pub(super) struct Settled {
    /// Identifiants de tours, et marques de missions.
    marks: VecDeque<String>,
    /// Automatisations dont le passage en cours a eu sa réponse : jusqu’à sa fin.
    runs: HashSet<String>,
}

impl Settled {
    fn holds(&self, mark: &str) -> bool {
        self.marks.iter().any(|known| known == mark)
    }

    fn mark(&mut self, mark: String) {
        if !self.holds(&mark) {
            self.marks.push_back(mark);
            if self.marks.len() > KEPT {
                self.marks.pop_front();
            }
        }
    }
}

/// La mission dont ce tour rend compte, ou qu’il mène.
fn mission_of(turn: &str) -> Option<&str> {
    let rest = turn.strip_prefix("task:").or_else(|| turn.strip_prefix("mission-"))?;
    rest.split(':').next().filter(|id| !id.is_empty())
}

impl Report {
    /// La suite réussie d’une question répondue, qui n’attend plus rien : elle ne se garde pas. Un échec, une nouvelle
    /// question, la suite d’une réunion ou un contenu demandé restent.
    pub(super) fn is_over(&self) -> bool {
        self.settled && !self.keeps() && self.suite.is_none()
    }
}

fn settle(report: &mut Report, turn: &str) {
    report.settled |= report.turn.as_deref() == Some(turn);
    for member in &mut report.members {
        settle(member, turn);
    }
}

impl Pill {
    pub(super) fn is_settled(&self, turn: &str) -> bool {
        self.settled.holds(turn)
    }

    pub(super) fn run_is_settled(&self, run: &str) -> bool {
        self.settled.runs.contains(run)
    }

    pub(super) fn end_settled_run(&mut self, run: &str) {
        self.settled.runs.remove(run);
    }

    /// La suite de ce tour ne se garde pas, y compris ce qu’il a déjà annoncé.
    pub(super) fn settle_turn(&mut self, turn: &str) {
        self.settled.mark(turn.to_string());
        if let Phase::Report { report } = &mut self.phase {
            settle(report, turn);
        }
        let later = self.later.iter_mut().map(|seen| &mut seen.report);
        for report in self.reports.iter_mut().chain(&mut self.unread).chain(later) {
            settle(report, turn);
        }
        self.unread.retain(|report| !report.is_over());
        self.later.retain(|seen| !seen.report.is_over());
    }

    /// Cette question a sa réponse : ce que son agent finit de dire dans le tour qui l’a posée, ou le passage qui
    /// l’attendait, n’est plus à garder.
    pub(super) fn settle_question(&mut self, question: &Question) {
        if let Some(turn) = &question.turn {
            self.settle_turn(turn);
        }
        if let Some(run) = &question.automation {
            self.settled.runs.insert(run.clone());
        }
    }

    /// La carte d’accord a eu sa réponse dans la conversation.
    pub(super) fn approval_answered(&mut self, approval: &str) {
        let asked = self.queue.iter().find(|question| question.approval.as_ref().is_some_and(|known| known.id == approval));
        if let Some(question) = asked.cloned() {
            self.settle_question(&question);
        }
    }

    /// Une mission relancée suit le tour qui la relance, réglé ou non.
    pub(super) fn asked_again(&mut self, mission: &str, settled: bool) {
        let (kept, dropped) = if settled { (MISSION, ASKED_AGAIN) } else { (ASKED_AGAIN, MISSION) };
        let dropped = format!("{dropped}{mission}");
        self.settled.marks.retain(|known| *known != dropped);
        self.settled.mark(format!("{kept}{mission}"));
    }

    pub(super) fn saved_settled(&self) -> Vec<&String> {
        self.settled.marks.iter().collect()
    }

    pub(super) fn restore_settled(&mut self, marks: Vec<String>) {
        for mark in marks {
            self.settled.mark(mark);
        }
    }
}

/// Ce tour descend-il d’une question répondue ? `marked` lit les marques, `asked_in` le tour qui a confié une mission.
fn descends(turn: &str, marked: impl Fn(&str) -> bool, asked_in: impl Fn(&str) -> Option<String>) -> bool {
    let mut turn = turn.to_string();
    for _ in 0..DEPTH {
        if marked(&turn) {
            return true;
        }
        let Some(mission) = mission_of(&turn) else { return false };
        if marked(&format!("{ASKED_AGAIN}{mission}")) {
            return false;
        }
        if marked(&format!("{MISSION}{mission}")) {
            return true;
        }
        let Some(before) = asked_in(mission) else { return false };
        turn = before;
    }
    false
}

/// [`descends`] sur la pastille. Un tour qui en descend est noté : ses annonces suivantes le savent. La base de l’espace
/// ne se lit que pour le retour d’une mission.
pub(super) fn follows_answer(state: &AppState, turn: &str) -> bool {
    let settled = descends(turn, |mark| pill().is_settled(mark), |mission| crate::kernel::blocking::run(|| state.port::<dyn crate::agents::api::Delegations>().task_turn(state, mission)));
    if settled {
        pill().settle_turn(turn);
    }
    settled
}

/// Ce que fait cette conversation en ce moment descend-il d’une question répondue ?
pub(super) fn working_follows_answer(state: &AppState, conversation: &str) -> bool {
    state.port::<dyn crate::agents::api::Sessions>().turn_of(state, conversation).is_some_and(|turn| follows_answer(state, &turn))
}

/// La coordinatrice relance ou complète une mission.
pub(crate) fn asked_again(state: &AppState, coordinator: &str, mission: &str) {
    if let Some(turn) = state.port::<dyn crate::agents::api::Sessions>().turn_of(state, coordinator) {
        let settled = follows_answer(state, &turn);
        pill().asked_again(mission, settled);
    }
}

#[cfg(test)]
mod tests;
