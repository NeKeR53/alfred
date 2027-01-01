//! Le pointeur et le clic sur l’icône d’Alfred, et la ligne des agents.

use super::activities::live_view;
use crate::kernel::state::AppState;
use std::sync::Arc;
use super::{AGENTS_AFTER, Agents, Phase, Pill, RECENT, background, home_life, pill, shared, stage, stop_what_runs, publish};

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
    stage::pointed(icon);
}

/// Le pointeur attend sur l’icône (`true`), ou a quitté l’icône et la pastille.
pub(super) fn hovered(over: bool) {
    let Some(state) = shared() else { return };
    let running = live_view::running();
    // Chez lui dans la barre, ses agents se voient déjà : il ne parle que de lui.
    let works = if home_life::spot().is_some() { running.alfred } else { running.anyone };
    let busy = works || running.listens || super::ties::muted().is_some();
    let (changed, says, agents) = {
        let mut pill = pill();
        (pill.point(over, busy), pill.hover, pill.agents == Agents::Pointed)
    };
    if changed {
        // Alfred le dit lui-même : le nom de l’icône ne le recouvre pas.
        state.port::<dyn crate::kernel::contracts::app::TrayMenu>().show_tooltip(!says);
        publish(&state, false);
    }
    if over || !agents {
        return;
    }
    background(async move {
        tokio::time::sleep(AGENTS_AFTER).await;
        let closes = {
            let mut pill = pill();
            let closes = pill.agents == Agents::Pointed && !stage::pointed_at();
            if closes {
                pill.agents = Agents::Closed;
            }
            closes
        };
        if closes {
            publish(&state, false);
        }
    });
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
