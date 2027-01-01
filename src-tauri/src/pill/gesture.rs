//! Ce que des mots font de ce qui est affiché, et l’écran qu’ils visent.




use super::question;
use super::answer::{Answer, Browse};
use super::question::{Item, Question};


use crate::ai::api::{Gesture};

/// Ce que des mots font de la question ou du contenu affiché.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    Browse(Browse),
    Close,
    /// Le contenu de cet élément s’ouvre.
    Show(String),
    /// L’accord pour l’action de cet élément.
    Approve(String),
    Decline(String),
    Change { item: String, text: String },
    /// « Modifie », sans dire quoi : la saisie s’ouvre.
    AskChange(String),
    /// Un élément, un choix ou un bouton.
    Answer(Answer),
    /// Le nom d’une voix, pour une question d’Alfred (`voices.rs`). `sure` : il s’applique ; sinon il se montre d’abord.
    Named { name: String, sure: bool },
    /// Rien de reconnu : l’agent interprète.
    Words,
}

/// Ce qui est affiché quand les mots arrivent : la question, et le contenu devant s’il y en a un.
#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub question: Question,
    pub front: Option<String>,
    /// Les pages du seul document montré ; 1 s’il ne se parcourt pas.
    pub pages: usize,
}

impl Screen {
    /// Il y a un suivant et un précédent : plusieurs contenus, ou les pages d’un seul.
    pub(super) fn has_several(&self) -> bool {
        self.pages > 1 || self.question.items.iter().filter(|item| item.show.is_some()).count() > 1
    }

    /// L’élément dont « envoie » parle, et le libellé de son bouton.
    pub(super) fn proposed(&self) -> Option<(&Item, &str)> {
        let item = match &self.front {
            Some(front) => self.question.item(self.question.meant(front)?)?.1,
            None => self.question.proposal()?.0,
        };
        let action = item.show.as_ref()?.action.as_ref()?;
        Some((item, &action.label))
    }

    /// Le bouton principal de la carte.
    pub(super) fn primary(&self) -> Option<&question::Action> {
        self.question.actions.iter().find(|action| action.primary && action.id != question::SHOW_ACTION)
    }

    pub(super) fn is(&self, question: &str, front: Option<&str>) -> bool {
        self.question.id == question && self.front.as_deref() == front
    }
}

/// Un geste compris par Laya, pour l’écran qu’elle a lu.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    pub(super) question: String,
    pub(super) front: Option<String>,
    pub gesture: Gesture,
    pub act: Act,
}

impl Heard {
    /// Un geste tel que Laya l’aurait lu.
    #[cfg(test)]
    pub fn read(screen: &Screen, gesture: Gesture, act: Act) -> Self {
        Self { question: screen.question.id.clone(), front: screen.front.clone(), gesture, act }
    }

    /// Vaut encore pour ce qui est affiché maintenant.
    pub fn holds_for(&self, screen: &Screen) -> bool {
        screen.is(&self.question, self.front.as_deref())
    }
}

#[cfg(test)]
impl Heard {
    pub fn of(gesture: Gesture, act: Act, question: &str, front: Option<&str>) -> Self {
        Self { question: question.to_string(), front: front.map(str::to_string), gesture, act }
    }
}
