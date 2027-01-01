//! Les réglages des réunions, et le modèle de transcription qui sert.

use std::path::PathBuf;
use std::sync::Arc;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use crate::ai::api::{Capability, LocalModels};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;
use crate::voice::api::{missing_model_message, Dictation, DictationChoice, Transcriber};

use super::diarize;
use super::stored::db;

pub(super) const SETTING: &str = "meetings";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Ancien modèle propre aux réunions, seulement relu pour être repris (`settings`). Le modèle local de
    /// transcription est maintenant celui de Réglages → Modèles d’IA, le même pour la dictée et les réunions.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// Langue parlée (`fr`, `en`… ; `auto` : détectée).
    pub language: String,
    /// Enregistrer aussi le son du système (les autres participants d’une visio).
    pub system_audio: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { model: String::new(), language: "fr".into(), system_audio: true }
    }
}

/// Les réglages des réunions. Un ancien modèle propre aux réunions est repris une fois comme modèle de transcription
/// d’Alfred, si aucun n’était choisi (sinon le choix de Modèles d’IA l’emporte), puis oublié.
pub fn settings(state: &AppState) -> AppResult<Settings> {
    let mut settings: Settings = crate::kernel::app_db::get_typed(&*db(state)?, SETTING)?.unwrap_or_default();
    if !settings.model.is_empty() {
        adopt_legacy_model(state, &settings.model)?;
        settings.model.clear();
        save_settings(state, &settings)?;
    }
    Ok(settings)
}

pub(super) fn adopt_legacy_model(state: &AppState, model: &str) -> AppResult<()> {
    let dictation = state.port::<dyn Dictation>();
    let Some(level) = dictation.model(model) else { return Ok(()) };
    if dictation.chosen(state)? || state.port::<dyn LocalModels>().wanted(state, Capability::Transcription).is_some() {
        return Ok(());
    }
    if level.path.is_some() {
        dictation.keep(state, level.id)
    } else {
        state.port::<dyn LocalModels>().want(state, Capability::Transcription, Some(level.id))
    }
}

pub(super) fn save_settings(state: &AppState, settings: &Settings) -> AppResult<()> {
    let settings = Settings { model: String::new(), ..settings.clone() };
    crate::kernel::app_db::set_setting(&*db(state)?, SETTING, &serde_json::to_value(settings)?)
}

/// Les modèles de transcription (téléchargés ou non) et celui de la séparation des voix.
///
/// Le modèle de transcription est celui de Réglages → Modèles d’IA (`settings.model` : celui choisi, même s’il manque
/// encore) : le changer ici le change aussi pour la dictée.
pub(super) fn models(state: &AppState) -> AppResult<Value> {
    let settings = settings(state)?;
    let dictation = state.port::<dyn Dictation>();
    let chosen = state.port::<dyn LocalModels>().wanted(state, Capability::Transcription)
        .or_else(|| dictation.choice(state).ok().and_then(|choice| choice.id))
        .unwrap_or_default();
    // Le modèle conseillé est celui d’Alfred pour toute la transcription : pas un autre propre aux réunions.
    let transcription = dictation.levels(state, &chosen)?;
    let mut shown = serde_json::to_value(&settings)?;
    shown["model"] = json!(chosen);
    Ok(json!({ "settings": shown, "transcription": transcription, "diarization": diarize::model_status(state) }))
}

/// Le modèle de transcription local qui sert, et son fichier. Un modèle choisi qui manque est nommé, avec où le
/// télécharger ; jamais un autre modèle à sa place.
pub(crate) fn transcription_model(state: &AppState) -> AppResult<(String, PathBuf)> {
    let wanted = state.port::<dyn LocalModels>().wanted(state, Capability::Transcription);
    let dictation = state.port::<dyn Dictation>();
    let missing = |id: &str| {
        let label = dictation.model(id).map_or(id, |level| level.label);
        AppError::new(missing_model_message(label))
    };
    match dictation.choice(state) {
        Ok(DictationChoice { path: Some(path), id, label }) => Ok((id.unwrap_or(label), path)),
        Ok(choice) => Err(wanted.as_deref().map_or_else(|| AppError::new(missing_model_message(&choice.label)), missing)),
        Err(error) => Err(wanted.as_deref().map_or(error, missing)),
    }
}

/// L’identifiant du modèle local retenu pour une réunion (gardé avec elle), vide s’il n’y en a pas.
pub(super) fn transcription_model_id(state: &AppState) -> String {
    transcription_model(state).map(|(id, _)| id).unwrap_or_default()
}

/// Le transcripteur local des réunions : le processus de dictée avec le modèle choisi dans Modèles d’IA.
pub(super) fn local_transcriber(state: &AppState, settings: &Settings) -> AppResult<Arc<dyn Transcriber>> {
    let (_, path) = transcription_model(state)?;
    state.port::<dyn Dictation>().transcriber(state, path, &settings.language)
}

/// La langue réglée des réunions.
pub(super) fn language_of(state: &AppState) -> String {
    settings(state).map(|settings| settings.language).unwrap_or_else(|_| "fr".into())
}
