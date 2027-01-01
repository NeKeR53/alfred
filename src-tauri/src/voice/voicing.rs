//! La voix d’une phrase et ce qui sait la dire.

use std::path::PathBuf;

use super::api::{BoxFuture, VoiceError};

/// Une voix à imiter : son enregistrement et ce qu’il dit (AP-169).
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct VoiceRef {
    pub reference: PathBuf,
    pub text: String,
    /// Quand elle a été faite : refaite au même endroit avec le même texte, c’est une autre voix.
    #[serde(default)]
    pub made: i64,
}

impl VoiceRef {
    /// Son identifiant dans la bibliothèque : le nom de son fichier.
    pub(super) fn id(&self) -> Option<&str> {
        self.reference.file_stem()?.to_str()
    }
}

/// La voix d’une phrase.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Voicing {
    /// Celle des réglages, celle du démarrage pour Qwen.
    #[default]
    Usual,
    Alfred,
    Computer,
    Kokoro,
    /// Une voix de la bibliothèque.
    Clone(VoiceRef),
}

/// Un backend de synthèse : `say` en local, ou plus tard une API.
pub trait Speaker: Send + Sync {
    /// Prononce `text` ; le futur se termine quand la phrase est dite. Lâcher le futur
    /// doit couper le son immédiatement : c'est ainsi que la file interrompt.
    fn speak(&self, text: String) -> BoxFuture<'static, Result<(), VoiceError>>;

    /// Phrase qui sera dite ensuite : un moteur lent la calcule d'avance, pendant que la
    /// précédente est dite. Sans effet par défaut.
    fn prepare_ahead(&self, _text: &str) {}

    /// Comme [`Self::speak`], avec la voix de cette phrase ; une synthèse qui n’en a qu’une l’ignore.
    fn speak_as(&self, text: String, _voicing: &Voicing) -> BoxFuture<'static, Result<(), VoiceError>> {
        self.speak(text)
    }

    fn prepare_as(&self, text: &str, _voicing: &Voicing) {
        self.prepare_ahead(text);
    }

    /// Joue aussi les phrases suivantes sur cette sortie (le micro de réunion, AP-13) ; `None` : la seule sortie par
    /// défaut. Rend `false` si la voix ne sait pas choisir sa sortie (seule la voix d'Alfred, Qwen, le sait).
    fn route(&self, _also: Option<&str>) -> bool {
        false
    }
}
