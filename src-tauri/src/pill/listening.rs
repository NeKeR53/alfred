//! Ce que la pastille sait de l’écoute d’une réunion : les notes, le micro, la vue en grand.


use serde::Serialize;
use super::{Report};
use crate::kernel::contracts::user::Part;

/// Ce que la pastille dit d’une écoute.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Note {
    pub(super) meeting: String,
    pub(super) text: String,
    /// Le micro s’ouvre encore : la phrase reste jusqu’à la suite.
    pub(super) opening: bool,
    /// Déjà lue, ou fermée.
    pub(super) told: bool,
    /// La panne, à relire d’un clic sur l’icône.
    pub(super) failure: Option<Report>,
}

/// La réunion qui s’enregistre.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Recording {
    pub meeting: String,
    pub title: String,
    pub phase: Mic,
}

/// Où en est son micro.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mic {
    Opening,
    On,
    /// Il ne donne aucun son.
    Muted,
}

/// La réunion montrée en grand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Big {
    pub id: String,
    pub view: Part,
}
