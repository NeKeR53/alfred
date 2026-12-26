//! Carte ou barre (AP-145) : une carte et le compteur seulement quand l’utilisateur doit agir. Le reste passe dans la
//! barre, puis s’en va : ni gardé, ni compté, ni remis plus tard. Le texte entier reste dans la conversation.
//!
//! Le tri se fait sur le genre du message, jamais sur ses mots.

/// Le genre d’un message de la pastille.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Une question, un choix, un brouillon ou une maquette à valider. Un accord est une question de la file.
    Question,
    /// Un travail arrêté par une panne : lui seul peut le relancer ou la réparer.
    Broken,
    /// Un contenu qu’il demande lui-même à voir.
    Asked,
    /// Tout le reste : transmis, commencé, avancement, message d’un agent, réponse, résultat, automatisation finie.
    News,
}

/// Faut-il qu’il agisse ?
pub fn needs_user(kind: Kind) -> bool {
    matches!(kind, Kind::Question | Kind::Broken)
}

/// Une carte dans la pile, comptée. La seule exception à [`needs_user`] : ce qu’il a demandé à voir.
pub fn keeps(kind: Kind) -> bool {
    needs_user(kind) || kind == Kind::Asked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_only_when_he_has_to_act() {
        for kind in [Kind::Question, Kind::Broken] {
            assert!(needs_user(kind) && keeps(kind), "{kind:?}");
        }
        assert!(!needs_user(Kind::Asked) && keeps(Kind::Asked));
        assert!(!needs_user(Kind::News) && !keeps(Kind::News));
    }
}
