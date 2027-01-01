//! La grande vue : ce qui s’y lit, page après page, et ce qui la referme.

use super::order;
use super::opened;
use super::answer;
use super::{Pages, Passing, Phase, Pill, Showing};

impl Pill {
    /// Les contenus se ferment. L’agent ne demandait rien : c’est fini. Il attend une réponse : la question reste.
    pub(super) fn close_preview(&mut self) {
        // Fermé depuis la vidéo d’un lien, c’est la diapo du lien qui se ferme.
        self.drop_clip();
        let Some((question, _)) = self.preview.take() else { return };
        self.closed = Some(order::Closed::Content(question.clone()));
        if self.question(&question).is_ok_and(|question| !question.awaits()) {
            self.forget(&question);
        }
    }

    /// Ce qui est devant l’utilisateur et peut porter un lien : le centre, sinon la pile, sinon le message de la barre.
    pub(super) fn showing(&self) -> Option<Showing> {
        if let Some((question, _)) = &self.preview {
            return Some(Showing::Content(question.clone()));
        }
        if self.stack_seen() {
            return self.front().map(Showing::Card);
        }
        if let Some(big) = &self.meeting {
            return Some(Showing::Meeting(big.id.clone()));
        }
        matches!(self.phase, Phase::Reply { .. } | Phase::Report { .. } | Phase::Failed { .. }).then_some(Showing::Message)
    }

    /// Le lien est ouvert, dans une autre application (AP-166) : ce qui le montrait s’en va, sans répondre à la question.
    /// Au centre, la carte revient (AP-162) ; une pop-up se range dans l’icône. Ce qui a changé depuis le clic reste, et ce
    /// que l’utilisateur dicte ou écrit aussi.
    pub(super) fn leave_for_link(&mut self, from: &Showing) {
        if self.is_taken() || self.showing().as_ref() != Some(from) {
            return;
        }
        match from {
            Showing::Content(id) => {
                self.close_preview();
                // Un contenu annoncé attend de nouveau, compté : c’est le chemin pour le retrouver (AP-167).
                if self.opening.as_ref().is_some_and(|opening| opening.question.id == *id) {
                    self.leave_view(opened::Exit::Waits);
                    if let Some(known) = self.contents.iter_mut().find(|known| known.question.id == *id) {
                        known.changed();
                    }
                }
            }
            Showing::Card(_) => {
                self.fold_stack();
            }
            Showing::Meeting(id) => {
                self.reduce(Some(id));
            }
            // Déjà lu : une réponse se retrouve dans sa conversation, une panne attend dans la pile.
            Showing::Message => {
                self.pass(Passing::Message);
                self.opened = false;
            }
        }
    }

    /// Un autre contenu passe devant. `false` : on était déjà au bout (pas de boucle, AP-92).
    pub(super) fn browse(&mut self, to: &answer::Browse) -> bool {
        let Some((question, front)) = self.preview.clone() else { return false };
        if self.pages().is_some() {
            return self.turn(to);
        }
        let next = self.question(&question).ok().and_then(|question| question.browse(&front, to)).map(str::to_string);
        let moved = next.as_ref().is_some_and(|item| *item != front);
        if let Some(item) = next {
            self.preview = Some((question, item));
        }
        moved
    }

    /// Les pages du document montré, s’il est seul et se parcourt.
    pub(super) fn pages(&self) -> Option<&Pages> {
        self.pages.as_ref().filter(|pages| pages.count > 1 && self.preview.as_ref() == Some(&pages.of))
    }

    /// La fenêtre a ouvert le document de devant : son nombre de pages. Seul un contenu unique se parcourt par pages.
    pub(super) fn paged(&mut self, item: &str, count: usize) {
        let Some(of) = self.preview.clone().filter(|(_, front)| front == item) else { return };
        let alone = self.question(&of.0).is_ok_and(|question| question.items.iter().filter(|item| item.show.is_some()).count() == 1);
        let at = self.pages.take().filter(|pages| pages.of == of).map_or(1, |pages| pages.at);
        self.pages = alone.then(|| Pages { of, count, at: at.clamp(1, count.max(1)) });
    }

    /// Une autre page passe devant. `false` : on était déjà au bout.
    pub(super) fn turn(&mut self, to: &answer::Browse) -> bool {
        let Some(Pages { count, at, .. }) = self.pages().cloned() else { return false };
        let page = match to {
            answer::Browse::Next => (at + 1).min(count),
            answer::Browse::Previous => (at - 1).max(1),
            answer::Browse::First => 1,
            answer::Browse::Last => count,
            answer::Browse::Page(page) => (*page).clamp(1, count),
            answer::Browse::Item(_) => at,
        };
        if let Some(pages) = &mut self.pages {
            pages.at = page;
        }
        page != at
    }
}
