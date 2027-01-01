//! Les pannes de la voix, en phrases pour l’utilisateur.

use super::{api, VoiceError};
use crate::kernel::error::AppError;

/// Les messages de `VoiceError` tels que `voice_error` les rend (majuscule, point final) : relevés dans `fr.json`
/// pour être traduits. `api.rs` les écrit dans ses attributs, que le relevé ne lit pas.
#[allow(dead_code)] // lue par `scripts/rust-messages.mjs`, jamais appelée : sans elle, ces textes perdent leur traduction
fn voice_error_texts(value: &str, program: &str) -> [String; 8] {
    [
        crate::kernel::i18n::fr(format!("Réglages vocaux invalides : {value}.")),
        crate::kernel::i18n::fr(format!("Modèle de dictée introuvable : {value}.")),
        crate::kernel::i18n::fr(format!("Impossible de lancer {program} : {value}.")),
        crate::kernel::i18n::fr(format!("Transcription impossible : {value}.")),
        crate::kernel::i18n::fr(format!("Micro indisponible : {value}.")),
        crate::kernel::i18n::fr(format!("Synthèse vocale impossible : {value}.")),
        crate::kernel::i18n::fr("Aucune écoute en cours.".to_string()),
        crate::kernel::i18n::fr("Moteur vocal arrêté.".to_string()),
    ]
}

pub(super) fn voice_error(error: VoiceError) -> AppError {
    if matches!(error, VoiceError::Mute) {
        return mute_error();
    }
    let text = error.to_string();
    let mut chars = text.chars();
    let first = chars
        .next()
        .map(|c| c.to_uppercase().collect::<String>())
        .unwrap_or_default();
    AppError::new(format!("{first}{}.", chars.as_str().trim_end_matches('.')))
}

/// Le micro est ouvert mais ne donne rien : la panne, et le geste à faire.
pub(super) fn mute_error() -> AppError {
    AppError::new(format!("Le micro ne donne aucun son. {}", api::mic_help()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_errors_read_as_sentences() {
        let error = voice_error(VoiceError::Config("la voix Kokoro est obligatoire".into()));
        assert_eq!(
            error.message,
            "Réglages vocaux invalides : la voix Kokoro est obligatoire."
        );
    }
}
