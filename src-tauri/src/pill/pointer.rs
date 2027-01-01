//! Le pointeur et le clic sur l’icône d’Alfred, et la ligne des agents.

use super::publish::hovered;

use crate::kernel::state::AppState;
use std::sync::Arc;
use super::{Agents, Phase, Pill, RECENT, background, pill, shared, stage, stop_what_runs, publish};

/// Clic sur l’icône d’Alfred.
pub fn icon_pressed() {
    let Some(state) = shared() else { return };
    background(async move {
        let resting = pill().phase == Phase::Closed;
        if resting || !stop_what_runs(&state).await {
            pill().press();
        }
        publish(&state, false);
    });
}

/// Alfred s’ouvre (double clic) : ce que le premier clic a montré se referme.
pub fn icon_left() {
    let Some(state) = shared() else { return };
    {
        let mut pill = pill();
        pill.agents = Agents::Closed;
        pill.hover = false;
        pill.leave_stack();
    }
    publish(&state, false);
}

/// Le pointeur arrive sur l’icône.
pub fn icon_pointed(icon: stage::Rect) {
    stage::pointed(icon, hovered);
}

/// Le raccourci « Voir les agents » : leur ligne s’ouvre à côté de l’icône, un second appui la referme.
pub(super) fn toggle_agents(state: &Arc<AppState>) {
    let keys = {
        let mut pill = pill();
        // Cachée derrière le centre (AP-162), elle ne se replie pas sans effet visible : elle repasse devant.
        if pill.stack_seen() && pill.fold_stack() {
            false
        } else if pill.shows_agents() {
            pill.agents = Agents::Closed;
            false
        } else if !pill.is_taken() && !pill.holds_nothing() {
            // Demandée au clavier, la pile se parcourt au clavier (AP-130).
            pill.open_kept();
            pill.uncover_stack();
            pill.give_keys()
        } else if !pill.is_taken() {
            // Une nouvelle reste due : elle revient quand la ligne se ferme.
            pill.set_news_aside();
            pill.dismiss();
            pill.agents = Agents::Kept;
            false
        } else {
            false
        }
    };
    publish(state, keys);
}

impl Pill {
    /// Clic sur l’icône. Il replie ce qui est ouvert ; sinon il ouvre la pile et les agents. Sans rien qui attende, la
    /// réponse récente, sauf si une carte est rentrée depuis ; sinon ce qui se retrouve ; sinon les agents.
    pub(super) fn press(&mut self) {
        self.hover = false;
        if self.stack_seen() && !self.is_taken() {
            self.fold_stack();
        } else if self.says_news() {
            self.open_said();
        } else if self.speaks() || self.agents != Agents::Closed || self.preview.is_some() || self.meeting.is_some() {
            self.dismiss();
        } else if self.count() > 0 {
            self.open_stack(None);
        } else {
            self.prune_later();
            let fresh = self.recent.as_ref().filter(|(_, _, at)| at.elapsed() < RECENT).map(|(_, _, at)| *at);
            if fresh.is_some_and(|at| self.returned.is_none_or(|back| at > back)) || (fresh.is_some() && self.later.is_empty()) {
                if let Some((text, reminder, _)) = self.recent.take() {
                    self.phase = Phase::Reply { text, reminder };
                    self.opened = true;
                }
            } else if !self.later.is_empty() {
                self.open_kept();
            } else {
                self.agents = Agents::Pointed;
            }
        }
    }

    /// Le pointeur s’arrête sur l’icône, ou s’en va. `busy` : Alfred a de quoi dire ce qu’il fait.
    pub(super) fn point(&mut self, over: bool, busy: bool) -> bool {
        let hover = over && !self.speaks() && !self.stack_seen() && self.agents == Agents::Closed && (busy || self.awaits_reply() || self.count() > 0);
        std::mem::replace(&mut self.hover, hover) != hover
    }
}
