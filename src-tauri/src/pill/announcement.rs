//! Un contenu annoncé, pas encore lu.








use super::questions::{Question};



/// Un contenu annoncé, en mémoire.
#[derive(Debug, Clone, PartialEq)]
pub struct Announced {
    pub question: Question,
    /// La cloche en a une ligne : elle la reprendra au démarrage.
    pub bell: bool,
    /// Une carte le tient (AP-167) : il ne sort ni de la mémoire ni de la base.
    pub(super) card: bool,
    /// Déjà dans la base.
    pub(super) saved: bool,
    /// Ouvert, ou lu dans son fil.
    pub(super) read: bool,
    /// Le travail qui l’a montré : son contenu suivant s’y ajoute tant que l’utilisateur n’a pas ouvert celui-ci.
    pub(super) run: Option<String>,
    /// Les contenus qu’il réunit (« 3 nouvelles », `news.rs`) : ouvert, ils sont lus.
    pub(super) held: Vec<String>,
}

impl Announced {
    pub(super) fn new(question: Question, bell: bool) -> Self {
        Self { question, bell, card: false, saved: false, read: false, run: None, held: Vec::new() }
    }

    /// Un contenu s’y ajoute : il est de nouveau à lire. La base l’apprendra.
    pub(super) fn changed(&mut self) {
        (self.saved, self.read) = (false, false);
    }

    #[cfg(test)]
    pub(super) fn is_read(&self) -> bool {
        self.read
    }

    /// `true` : il ne l’était pas encore. La base l’apprendra.
    pub(super) fn mark_read(&mut self) -> bool {
        let new = !std::mem::replace(&mut self.read, true);
        self.saved &= !new;
        new
    }
}
