//! Un récit en cours : ses étapes, ce qui le retient, ce que la vue en montre.



use super::question;
use std::time::{Duration, Instant};
use serde::Serialize;








/// Pourquoi le récit attend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Hold {
    /// L’utilisateur parle ou écrit : il repart de lui-même s’il n’en sort rien.
    Hears,
    /// « Pause », une question, « Arrêter la voix » : il attend « reprends » ou « suivant ».
    Asked,
    /// Quelqu’un a parlé par-dessus (AP-171) : sans rien à en tirer, il repart.
    Barged,
}

/// Une étape : un contenu ou une page, et ses mots.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Step {
    pub(super) item: String,
    /// La page d’un document montré seul.
    pub(super) page: Option<usize>,
    pub(super) say: String,
    /// Un son ou une vidéo (AP-179) : après ses mots, l’étape la lit et attend sa fin.
    pub(super) film: bool,
    /// La voix demandée pour ces mots (AP-169) : la pause, la reprise et la réécoute la gardent.
    pub(super) voice: Option<question::TaleVoice>,
}

/// Le récit en cours.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Tale {
    /// La question qui porte les contenus.
    pub(super) of: String,
    pub(super) steps: Vec<Step>,
    pub(super) at: usize,
    /// Octets de l’étape déjà dits : le début d’une phrase.
    pub(super) said: usize,
    /// Ce lancement : il change à chaque étape et à chaque reprise.
    pub(super) run: u64,
    /// Quand ses mots ont commencé, et le temps prévu pour ce qui reste.
    pub(super) begun: Option<Instant>,
    pub(super) lasts: f32,
    /// Temps passé avant la pause.
    pub(super) spent: Option<Duration>,
    pub(super) hold: Option<Hold>,
    pub(super) muted: bool,
    pub(super) done: bool,
    pub(super) rate: f32,
    /// En conversation continue (AP-171) : une phrase à la fois, pour que le micro rende ce qui se dit entre deux.
    pub(super) gaps: bool,
    /// « Raconte-la à voix haute » : elle se dit même pendant une réunion.
    pub(super) aloud: bool,
    /// Les mots de cette étape sont passés : sa vidéo se regarde (AP-179).
    pub(super) watching: bool,
}

/// Le récit, pour la grande vue.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Telling {
    pub text: String,
    /// Longueur déjà dite, comme JavaScript la compte.
    pub said: usize,
    pub lasts: f32,
    pub state: &'static str,
    pub muted: bool,
    /// Le nom de sa voix, quand ce n’est pas la voix principale.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    /// Cette voix n’a pas pu servir : une autre parle.
    #[serde(rename = "voiceFailed", skip_serializing_if = "std::ops::Not::not")]
    pub voice_failed: bool,
}

pub(super) const GLANCE: f32 = 4.0;
