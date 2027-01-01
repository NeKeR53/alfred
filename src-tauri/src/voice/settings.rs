//! Les réglages de la voix tels qu’ils servent : la voix en usage, les chemins par défaut, le modèle de dictée.

use super::adapters::disk;
use super::api::DictationChoice;
use super::graphics::{self, fits_alfred_voice};
use super::migration::migrate;
use super::stored::{stored_config, voice_dir};
use super::{config, dictation_models, speech_model, VoiceConfig};
use crate::ai::api::{Capability, LocalModels};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

/// La voix d’Alfred : l’échantillon cloné par Qwen3-TTS.
const ALFRED_REFERENCE: &[u8] = include_bytes!("alfred-majordome.wav");

/// La voix qui sert vraiment, d’après les réglages enregistrés, ce qui est téléchargé et la carte graphique.
pub(crate) fn backend_in_use(state: &AppState, config: &VoiceConfig) -> String {
    let wanted = state.port::<dyn LocalModels>().wanted(state, Capability::Speech).as_deref() == Some(config::TTS_QWEN);
    graphics::backend_in_use(&config.tts_backend, speech_model::paths().is_some(), wanted, fits_alfred_voice()).to_string()
}

/// Les réglages, avec les chemins par défaut de la voix d’Alfred : le Python qu’Alfred installe, et
/// l’échantillon fourni avec l’application (écrit au besoin dans le dossier de la voix).
pub(super) fn effective_config(state: &AppState) -> AppResult<VoiceConfig> {
    let mut config = load_config(state)?;
    // Niveau de Whisper choisi : son fichier dans le cache, ou ce qui manque.
    if let Some(level) = config.whisper_level.clone() {
        match dictation_models::find(&level).and_then(dictation_models::Level::path) {
            Some(path) => config.whisper_model = path,
            None => {
                config.whisper_model = std::path::PathBuf::new();
                config.whisper_missing = Some(level);
            }
        }
    }
    config.tts_backend = backend_in_use(state, &config);
    if let Some((talker, codec)) = speech_model::paths() {
        (config.qwen_talker, config.qwen_codec) = (Some(talker), Some(codec));
    }
    // L’échantillon repris dans la bibliothèque ne sert plus au démarrage : la voix principale part avec chaque phrase.
    if config.library_migrated || config.qwen_reference.is_none() {
        let path = voice_dir(state).join("alfred-majordome.wav");
        if disk::size_of(&path) != Some(ALFRED_REFERENCE.len() as u64) {
            disk::write_sample(&voice_dir(state), &path, ALFRED_REFERENCE)
                .map_err(|error| {
                    AppError::new(format!("Écriture de la voix d’Alfred impossible : {error}"))
                })?;
        }
        config.qwen_reference = Some(path);
        config.qwen_reference_text = config::ALFRED_REFERENCE_TEXT.into();
    }
    Ok(config)
}

/// Le modèle de transcription choisi, présent ou non. Rien de choisi : une erreur qui dit où choisir.
pub fn dictation_choice(state: &AppState) -> AppResult<DictationChoice> {
    let config = load_config(state)?;
    if let Some(id) = config.whisper_level {
        let level = dictation_models::find(&id)
            .ok_or_else(|| AppError::new(format!("Modèle de transcription inconnu : {id}.")))?;
        return Ok(DictationChoice { id: Some(level.id.to_string()), label: level.label.to_string(), path: level.path() });
    }
    let file = config::expand_home(&config.whisper_model);
    if file.as_os_str().is_empty() {
        return Err(AppError::new(
            "Aucun modèle de transcription n’est choisi : Réglages › Modèles › Voir, entendre, chercher.",
        ));
    }
    let label = file.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_else(|| file.display().to_string());
    Ok(DictationChoice { id: None, label, path: disk::installed(&file).then_some(file) })
}

/// La dictée locale est-elle prête (modèle choisi et présent) ? Sans écrire sur le disque.
pub fn dictation_ready(state: &AppState) -> bool {
    let Ok(mut config) = load_config(state) else { return false };
    if let Some(level) = config.whisper_level.clone() {
        match dictation_models::find(&level).and_then(dictation_models::Level::path) {
            Some(path) => config.whisper_model = path,
            None => return false,
        }
    }
    config.check().is_ok()
}

pub fn load_config(state: &AppState) -> AppResult<VoiceConfig> {
    Ok(migrate(state, stored_config(state)?))
}
