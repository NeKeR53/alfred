//! Erreurs du moteur vocal.

use std::io;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum VoiceError {
    #[error("réglages vocaux invalides : {0}")]
    Config(String),
    #[error("modèle de dictée introuvable : {}", .0.display())]
    ModelMissing(PathBuf),
    #[error("impossible de lancer {program} : {source}")]
    Spawn {
        program: String,
        #[source]
        source: io::Error,
    },
    #[error("transcription impossible : {0}")]
    Transcription(String),
    #[error("micro indisponible : {0}")]
    Capture(String),
    /// Micro ouvert, mais aucun son n'en sort (coupé, débranché, ou refusé par le système).
    #[error("le micro ne donne aucun son")]
    Mute,
    #[error("synthèse vocale impossible : {0}")]
    Speech(String),
    #[error("aucune écoute en cours")]
    NotListening,
    #[error("moteur vocal arrêté")]
    Closed,
}
