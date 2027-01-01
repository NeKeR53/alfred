//! Les passages d’automatisation finis, que la pastille apprend en se prenant.
use super::{Pill};









#[cfg(not(test))]




/// Un passage de `automation` est fini : le suivant porte le même nom, et fait sa propre nouvelle, même si celle-ci n’est
/// pas encore ouverte.
///
/// N’attend jamais la pastille (AP-185) : le passage rend sa place même si elle ne répond pas. La pastille l’apprend
/// en se prenant, donc avant la nouvelle du suivant.
pub fn passage_ended(automation: &str) {
    ended().push(automation.to_string());
}

pub(super) fn ended() -> std::sync::MutexGuard<'static, Vec<String>> {
    static ENDED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    ENDED.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Les passages finis depuis la dernière prise de la pastille.
pub(super) fn note_ended(pill: &mut super::Pill) {
    for automation in std::mem::take(&mut *ended()) {
        pill.work_ended(&automation);
        pill.end_settled_run(&automation);
    }
}

impl Pill {
    /// Ce travail est fini : plus rien ne s’ajoute à ses nouvelles.
    pub(super) fn work_ended(&mut self, run: &str) {
        for known in self.contents.iter_mut().filter(|known| known.run.as_deref() == Some(run)) {
            known.run = None;
        }
    }

    pub(super) fn end_settled_run(&mut self, run: &str) {
        self.settled.runs.remove(run);
    }
}
