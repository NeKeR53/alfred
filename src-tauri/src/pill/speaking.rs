//! Avec qui la pastille parle maintenant.



use super::{other_leader, pill, Pill, FRESH};
use crate::ai::api::Target;
use crate::kernel::state::AppState;

impl Pill {
    /// La conversation qui vient de parler.
    pub(super) fn speaking(&self) -> Option<String> {
        self.exchange.as_ref().filter(|exchange| exchange.at.elapsed() < FRESH).map(|exchange| exchange.conversation.clone())
    }
}

/// L’agent qui vient de parler ; rien si c’est Alfred, un worker, ou si l’échange est trop ancien.
pub(super) fn current(state: &AppState) -> Option<Target> {
    let conversation = pill().speaking()?;
    crate::kernel::blocking::run(|| {
        let (id, name) = other_leader(state, &conversation)?;
        state.port::<dyn crate::agents::api::Roster>().find(state, &id).ok().flatten().map(|_| Target { id, name })
    })
}
