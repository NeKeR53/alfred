//! Une demande libre partie de la pastille, et à qui elle est confiée.

use serde::Serialize;

/// Une demande libre partie de la pastille. Alfred dit « Mails s’en occupe » quand l’aiguilleur l’a confiée seul, ou
/// quand une correction l’a confiée à un autre agent (AP-91).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Sent {
    /// La demande de la pastille à laquelle elle appartient : une autre l’efface.
    pub(super) generation: u64,
    pub(super) text: String,
    /// Agents qui l’ont reçue ; la flèche n’en montre qu’un, sans doute possible.
    pub(super) to: Vec<Handed>,
    /// Un agent l’a rendue : Alfred choisit, et la flèche suit son choix.
    pub(super) given_back: bool,
    /// « Mails s’en occupe » a été dit.
    pub(super) told: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Handed {
    pub(super) id: String,
    pub(super) name: String,
    /// On l’a vu au travail depuis : quand il s’arrête, il a fini.
    pub(super) worked: bool,
}

/// [`Sent`], pour la fenêtre.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SentView {
    pub text: String,
    /// Nom de l’agent ; absent : Alfred s’en occupe, ou plusieurs agents.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Déjà annoncé : il ne se redit qu’au survol de l’icône.
    pub told: bool,
}
