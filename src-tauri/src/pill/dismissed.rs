//! Les cartes « suite » fermées : la réunion le note, en arrière-plan.





use super::{pill};
use crate::meetings::api::{Followups};
use crate::kernel::state::AppState;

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
    super::adapters::tasks::aside(move || closed.iter().for_each(|id| dismiss(&state, id)));
}

pub(super) fn dismiss(state: &AppState, id: &str) {
    if let Err(error) = state.port::<dyn Followups>().take(state, id, &[]) {
        log::warn!("Réunion {id} : carte fermée non notée ({})", error.message);
    }
}
