//! Le moteur en marche : construit au premier usage, arrêté quand les réglages changent.

use std::sync::Arc;

use serde_json::Value;
use tokio::sync::broadcast;

use super::engine::VoiceEngine;
use super::holder::{set_owner, voice};
use super::messages::voice_error;
use super::settings::effective_config;
use super::stt::Transcriber;
use super::voicing::Speaker;
use super::{config, service, VoiceConfig};
use crate::ai::api::{Capability, Engines, Inference};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

/// Événement poussé vers l’interface, avec un [`VoiceEvent`] pour charge.
pub(super) const EVENT: &str = "voice:event";

/// Le moteur, construit au besoin, et la tâche qui relaie ses événements à l’interface.
pub(super) async fn engine(state: &Arc<AppState>) -> AppResult<Arc<VoiceEngine>> {
    let mut config = effective_config(state)?;
    if !config.enabled {
        return Err(AppError::new(
            "La voix est désactivée (Réglages › Voix).",
        ));
    }
    let mut slot = voice().engine.lock().await;
    if let Some(engine) = slot.as_ref() {
        return Ok(engine.clone());
    }
    // Un service (le sien, celui d’Alfred) pour la dictée ou la voix : rien de local à charger pour elle.
    let (transcriber, speaker) = services(state, &config).await?;
    // Voix d’Alfred pas encore installée : la voix du système parle en attendant.
    if config.tts_backend == config::TTS_QWEN && config.check_speech().is_err() {
        config.tts_backend = config::TTS_SYSTEM.into();
    }
    let engine = Arc::new(VoiceEngine::start_with(&config, transcriber, speaker).map_err(voice_error)?);
    let mut events = engine.subscribe();
    let relay = Arc::downgrade(state);
    tokio::spawn(async move {
        loop {
            match events.recv().await {
                Ok(event) => match relay.upgrade() {
                    Some(state) => {
                        // Une erreur du moteur part dans la langue de l’utilisateur.
                        let mut value = serde_json::to_value(&event).unwrap_or(Value::Null);
                        crate::kernel::i18n::translate_fields(&mut value, &["message", "error"]);
                        state.emit(EVENT, value)
                    }
                    None => return,
                },
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return,
            }
        }
    });
    *slot = Some(engine.clone());
    Ok(engine)
}

type Services = (Option<Arc<dyn Transcriber>>, Option<Arc<dyn Speaker>>);

/// La dictée et la voix d’un service, si l’utilisateur les y envoie (`ai_providers`).
async fn services(state: &Arc<AppState>, config: &VoiceConfig) -> AppResult<Services> {
    let (engines, inference) = (state.port::<dyn Engines>(), state.port::<dyn Inference>());
    let transcriber = engines.resolve(state, Capability::Transcription)
        .await?
        .remote()
        .map(|remote| Arc::new(service::ServiceTranscriber::new(inference.clone(), remote.clone(), &config.language)) as Arc<dyn Transcriber>);
    let speaker = engines.resolve(state, Capability::Speech)
        .await?
        .remote()
        .map(|remote| Arc::new(service::ServiceSpeaker::new(inference.clone(), remote.clone())) as Arc<dyn Speaker>);
    Ok((transcriber, speaker))
}

/// Essais : le moteur est celui de [`use_mute_voice`].
#[cfg(test)]
static MUTE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Essais : la voix passe par un faux moteur. Rend les phrases qu’il a commencées.
#[cfg(test)]
pub(crate) async fn use_mute_voice() -> impl Fn() -> Vec<String> {
    let (engine, started) = super::engine::tests::mute_engine();
    let mut slot = voice().engine.lock().await;
    MUTE.store(true, std::sync::atomic::Ordering::SeqCst);
    *slot = Some(engine);
    started
}

/// Essais : retire le faux moteur.
#[cfg(test)]
pub(crate) async fn drop_voice() {
    let mut slot = voice().engine.lock().await;
    MUTE.store(false, std::sync::atomic::Ordering::SeqCst);
    *slot = None;
}

/// Arrête le moteur (micro, lecture, processus de dictée) ; le prochain usage le refait avec les réglages du moment.
pub(super) async fn reset(state: &AppState) {
    let mut slot = voice().engine.lock().await;
    // Le faux moteur d’un essai reste : un essai voisin qui change les réglages de la voix ne le remplace pas par le vrai.
    #[cfg(test)]
    if MUTE.load(std::sync::atomic::Ordering::SeqCst) {
        return set_owner(state, None);
    }
    let engine = slot.take();
    drop(slot);
    if let Some(engine) = engine {
        engine.shutdown().await;
    }
    // La réunion en cours l’apprend aussi : sinon, la voix de l’utilisateur y reste coupée.
    set_owner(state, None);
}
