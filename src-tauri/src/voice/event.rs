//! Ce que le moteur vocal publie.

use serde::Serialize;

/// Ce que le moteur publie, pour l'interface. Sérialisé tel quel vers le front
/// (`{"type": "partial", "text": "..."}`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum VoiceEvent {
    /// Niveau du micro pendant l'appui (RMS sur 50 ms, entre 0 et 1).
    Level {
        rms: f32,
    },
    /// Hypothèse en cours d'appui ; chacune remplace la précédente.
    Partial {
        text: String,
    },
    /// Transcription au relâchement ; toujours après la dernière partielle.
    Final {
        text: String,
    },
    SpeechStarted,
    /// Phrase confiée à la synthèse, émise à son lancement : son texte exact.
    Utterance {
        text: String,
    },
    /// Fin du discours : dit jusqu'au bout, ou coupé.
    SpeechFinished {
        interrupted: bool,
    },
    /// Erreur survenue hors d'un appel (partielle, synthèse, flux micro).
    Error {
        message: String,
    },
}
