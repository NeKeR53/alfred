//! « Fermer » et Échap : ce qui se retire de l’écran, un pas à la fois.

use super::{Agents, Phase, Pill, Surface};

impl Pill {
    /// Échap : tout ce qui est ouvert rentre dans l’icône ; les questions se rangent, les nouvelles attendent.
    pub fn dismiss(&mut self) {
        self.dismissed = Some(self.generation);
        self.fold_stack();
        self.agents = Agents::Closed;
        self.opened = false;
        self.done = None;
        self.heard();
        self.close_preview();
        self.meeting = None;
        self.leaves_meeting();
        let left = std::mem::take(&mut self.phase);
        self.keep(left);
    }

    /// Ce qui est à l’écran s’en va, lu : la cloche ne le reprendra pas.
    fn close_news(&mut self) {
        if let Phase::Report { report } = std::mem::take(&mut self.phase) {
            let told = if report.members.is_empty() { vec![report] } else { report.members };
            for report in told {
                self.told_read(report);
            }
        }
        self.opened = false;
    }

    /// Échap devant des contenus : d’abord ce qu’on dit ou écrit à leur sujet, puis les contenus (AP-90), puis la
    /// réunion en grand. Devant la pile : la dictée ou la saisie, puis la pile.
    pub(super) fn step_back(&mut self) {
        if (self.preview.is_some() || self.meeting.is_some() || (self.stack.open && self.is_taken())) && self.phase != Phase::Closed {
            self.dismissed = Some(self.generation);
            self.phase = Phase::Closed;
        } else if self.leave_clip() {
            // La diapo du lien revient.
        } else if self.preview.is_some() && (self.meeting.is_some() || self.stack.open) {
            self.close_preview();
        } else if self.meeting.is_some() && self.stack.open && !self.stack_seen() {
            self.reduce(None);
        } else {
            self.dismiss();
        }
    }

    /// « Fermer » sur un message ou une carte : lui seul s’en va (AP-61). Une écoute, une saisie ou une
    /// réflexion en cours continue ; une question fermée se range dans l’icône.
    pub(super) fn close(&mut self, surface: Surface) {
        match surface {
            Surface::Message => {
                if matches!(
                    self.phase,
                    Phase::Reply { .. } | Phase::Report { .. } | Phase::Failed { .. } | Phase::Confirmed { .. }
                ) {
                    self.close_news();
                }
            }
            // Une question d’Alfred se range comme les autres : elle ne ressort pas seule, l’icône la compte (AP-167).
            Surface::Question => {
                self.fold_stack();
            }
        }
    }
}
