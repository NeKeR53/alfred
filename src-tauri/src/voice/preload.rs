//! Le moteur préparé d’avance, et refait quand un réglage ou un service change.

use std::sync::Arc;

use super::reply;
use super::running::{engine, reset};
use super::settings::effective_config;
use super::{config, shelf};
use crate::ai::api::{Capability, Engines};
use crate::kernel::state::AppState;

/// La dictée passe-t-elle par un service ?
async fn remote_dictation(state: &Arc<AppState>) -> bool {
    state.port::<dyn Engines>()
        .resolve(state, Capability::Transcription)
        .await
        .is_ok_and(|provider| provider.remote().is_some())
}

/// Suit ce qui coupe la voix (AP-89). Charge la voix d’Alfred et le modèle de dictée en arrière-plan, pour que la première lecture et la
/// première dictée n’attendent pas leur chargement (≈ 10 s). Rien si la voix est coupée.
pub fn preload(state: Arc<AppState>) {
    reply::watch_muted(&state);
    shelf::startup(&state);
    tokio::spawn(async move {
        let Ok(config) = effective_config(&state) else {
            return;
        };
        // Seuls les modèles lents à charger méritent d’être préparés : la voix du système parle tout de suite.
        let alfred_voice = config.tts_backend == config::TTS_QWEN && config.check_speech().is_ok();
        let dictation = config.check().is_ok() && !remote_dictation(&state).await;
        if !config.enabled || !(alfred_voice || dictation) {
            return;
        }
        // Construire le moteur lance le processus de la voix d’Alfred, qui charge et préchauffe son modèle.
        let Ok(engine) = engine(&state).await else {
            return;
        };
        if dictation {
            let _ = engine.warm_up().await;
        }
    });
}

/// Un fournisseur de la dictée ou de la voix a changé (`ai_providers`) : le moteur se refait au prochain usage, et
/// se recharge en arrière-plan si la voix est active.
pub async fn reload(state: &Arc<AppState>) {
    reset(state).await;
    preload(state.clone());
}
