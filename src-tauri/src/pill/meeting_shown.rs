//! La réponse en réunion, montrée par la pastille.

use super::meeting_view;
use crate::kernel::state::AppState;
use super::{Agents, Phase, pill, publish};

/// La pastille montre l’étape de « Répondre en réunion ».
pub(super) fn meeting_show(state: &AppState, view: meeting_view::View) {
    {
        let mut pill = pill();
        if !matches!(pill.phase, Phase::Meeting { .. }) {
            pill.set_news_aside();
            pill.generation += 1;
            pill.dismissed = None;
            pill.agents = Agents::Closed;
            pill.preview = None;
        }
        pill.phase = Phase::Meeting { view };
    }
    publish(state, false);
}

/// Le parcours est fini : la pastille se ferme, ou garde la panne affichée (« Ouvrir », « Fermer »).
pub(super) fn meeting_ended(state: &AppState, end: meeting_view::End) {
    {
        let mut pill = pill();
        if !matches!(pill.phase, Phase::Meeting { .. }) {
            return;
        }
        if !matches!(end, meeting_view::End::Failed(_)) {
            pill.phase = Phase::Closed;
        }
    }
    publish(state, false);
}

/// Ferme une carte de « Répondre en réunion » restée affichée.
pub(super) fn meeting_close(state: &AppState) {
    {
        let mut pill = pill();
        if !matches!(pill.phase, Phase::Meeting { .. }) {
            return;
        }
        pill.phase = Phase::Closed;
    }
    publish(state, false);
}
