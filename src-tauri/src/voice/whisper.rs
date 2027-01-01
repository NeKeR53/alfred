//! Les modèles de dictée : les lister, en choisir un, le télécharger, le supprimer.

use std::sync::Arc;

use serde_json::Value;

use super::preload::preload;
use super::running::reset;
use super::settings::load_config;
use super::stored::{lock_db, SETTING};
use super::{dictation_models, missing_model_message};
use crate::kernel::app_db;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

/// Les modèles de dictée, pour Réglages.
pub(super) fn whisper_levels(state: &AppState) -> AppResult<Value> {
    let config = load_config(state)?;
    Ok(dictation_models::status(
        config.whisper_level.as_deref(),
        &config.whisper_model,
    ))
}

/// Choisit un niveau déjà téléchargé : la dictée s’en sert tout de suite (le moteur est refait).
pub(crate) async fn use_whisper_level(state: &Arc<AppState>, id: &str) -> AppResult<Value> {
    let level = dictation_models::find(id)
        .ok_or_else(|| AppError::new(format!("Modèle de dictée inconnu : {id}.")))?;
    if level.path().is_none() {
        return Err(AppError::new(missing_model_message(level.label)));
    }
    let mut config = load_config(state)?;
    config.whisper_level = Some(level.id.to_string());
    app_db::set_setting(&*lock_db(state)?, SETTING, &serde_json::to_value(config)?)?;
    reset(state).await;
    preload(state.clone());
    state.emit(dictation_models::EVENT, Value::Null);
    whisper_levels(state)
}

/// Supprime un niveau téléchargé pour libérer la place. Si c’est celui de la dictée, le moteur est arrêté : la
/// dictée dit alors que le niveau n’est plus téléchargé, jusqu’à ce qu’un autre soit choisi.
pub(super) async fn remove_whisper_level(state: &Arc<AppState>, id: &str) -> AppResult<Value> {
    let level = dictation_models::find(id)
        .ok_or_else(|| AppError::new(format!("Modèle de dictée inconnu : {id}.")))?;
    if dictation_models::downloading() == Some(level.id) {
        return Err(AppError::new(format!(
            "{id} est en cours de téléchargement : attendez la fin pour le supprimer."
        )));
    }
    let in_use = load_config(state)?.whisper_level.as_deref() == Some(level.id);
    if in_use {
        // Le processus de dictée lâche le fichier avant qu’il soit effacé.
        reset(state).await;
    }
    level
        .spec
        .discard()
        .map_err(|error| AppError::new(format!("{id} n’a pas pu être supprimé : {error}.")))?;
    state.emit(dictation_models::EVENT, Value::Null);
    whisper_levels(state)
}

/// Télécharge un niveau par la source des modèles ; une fois là, la dictée s’en sert.
pub(super) fn download_whisper_level(state: &Arc<AppState>, id: &str) -> AppResult<Value> {
    dictation_models::download(state.clone(), id, |state, level| async move {
        if let Err(error) = use_whisper_level(&state, level).await {
            log::warn!("[voix] niveau {level} téléchargé mais pas choisi : {}", error.message);
        }
    })?;
    whisper_levels(state)
}
