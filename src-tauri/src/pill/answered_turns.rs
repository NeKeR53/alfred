//! Les tours dont la demande a déjà sa réponse.

use std::collections::{HashSet, VecDeque};



#[derive(Debug, Default)]
pub(super) struct Settled {
    /// Identifiants de tours, et marques de missions.
    pub(super) marks: VecDeque<String>,
    /// Automatisations dont le passage en cours a eu sa réponse : jusqu’à sa fin.
    pub(super) runs: HashSet<String>,
}

impl Settled {
    pub(super) fn holds(&self, mark: &str) -> bool {
        self.marks.iter().any(|known| known == mark)
    }

    pub(super) fn mark(&mut self, mark: String) {
        if !self.holds(&mark) {
            self.marks.push_back(mark);
            if self.marks.len() > KEPT {
                self.marks.pop_front();
            }
        }
    }
}

pub(super) const KEPT: usize = 256;
