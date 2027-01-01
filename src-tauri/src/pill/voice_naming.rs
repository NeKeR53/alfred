//! La voix de la réunion à nommer : la question d’Alfred et le pas qui suit.






use super::questions::{Question};



use crate::meetings::api::{Guess, Moment};

/// Ce que demande Alfred.
#[derive(Debug, Clone, PartialEq)]
pub enum Own {
    /// De qui est la voix de ce moment ?
    Name { meeting: String, number: i64, at: Moment, guess: Option<Guess>, known: Vec<String> },
    /// Garder la voix de cette personne ?
    Keep { meeting: String, at: Moment, name: String },
}

impl Own {
    pub fn meeting(&self) -> &str {
        match self {
            Own::Name { meeting, .. } | Own::Keep { meeting, .. } => meeting,
        }
    }
}

/// Ce qu’il reste à faire hors du verrou de la pastille.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// Le nom s’applique ; à la fin du délai d’« Annuler », Alfred demande s’il garde la voix.
    /// `replaces` : il corrige celui qui vient d’être donné.
    Name { question: String, meeting: String, at: Moment, name: String, replaces: bool },
    Undo { question: String, meeting: String },
    Refuse { meeting: String, at: Moment, voice: String },
    Play { meeting: String, at: Moment },
    Keep { meeting: String, at: Moment, name: String },
}

/// Un nom appliqué, tant qu’il s’annule.
#[derive(Debug, Clone)]
pub(super) struct Applied {
    pub(super) question: Question,
    pub(super) name: String,
}
