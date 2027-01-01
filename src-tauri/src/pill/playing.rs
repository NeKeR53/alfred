//! La lecture d’un son ou d’une vidéo : le lecteur, le détour, ce que la vue en montre.





use super::story;
use serde::{Deserialize, Serialize};



/// Le lecteur du contenu de devant.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Player {
    pub(super) of: (String, String),
    pub(super) playing: bool,
    /// Mis en pause parce qu’il parle : il repart de lui-même.
    pub(super) held: bool,
    pub(super) position: f64,
    pub(super) duration: f64,
    /// Numéro de la dernière demande du cœur.
    pub(super) serial: u64,
    pub(super) seek: Option<Seek>,
    pub(super) start: Option<u32>,
    /// Fin voulue de l’extrait.
    pub(super) end: Option<u32>,
    pub(super) ended: bool,
    pub(super) failed: bool,
}

/// Un instant demandé à la vue : un autre jeton le rejoue.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Seek {
    pub at: f64,
    pub token: u64,
}

/// Ce que la vue fait de son lecteur.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MediaView {
    pub playing: bool,
    pub serial: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seek: Option<Seek>,
}

/// Ce que la vue rend.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Heard {
    pub question: String,
    pub item: String,
    pub serial: u64,
    pub playing: Option<bool>,
    /// Absente : la vue ne dit que la lecture ou la pause.
    pub position: Option<f64>,
    pub duration: f64,
    pub ended: bool,
    pub failed: bool,
}

/// Une vidéo ouverte par un lien, et ce qu’elle a pris la place de.
#[derive(Debug)]
pub(super) struct Detour {
    pub(super) clip: String,
    pub(super) back: (String, String),
    pub(super) tale: Option<story::Tale>,
    /// Le récit parlait : il reprend au retour.
    pub(super) resumes: bool,
}
