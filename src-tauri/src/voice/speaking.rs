//! La file de lecture : dire une phrase jusqu’au bout, la couper, choisir sa sortie.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::broadcast;

use super::api::Speaker;
use super::chosen_voice::{remember, remembered, voicing};
use super::event::VoiceEvent;
use super::holder::voice;
use super::running::engine;
use super::shelf::stop_play;
use super::spoken_trace::{keep_spoken, show_said};
use super::speech_worker;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

/// Garde-fou d’une lecture attendue jusqu’au bout.
const MAX_SPEECH: Duration = Duration::from_secs(600);

/// Texte lu en une fois, au plus.
const MAX_SPEECH_CHARS: usize = 20_000;

/// Joue un court extrait de réunion sur le haut-parleur, jusqu’à sa fin ou `stop`.
pub(crate) fn play_clip(samples: &[f32], rate: u32, stop: &std::sync::atomic::AtomicBool) -> Result<(), String> {
    speech_worker::play_clip(samples, rate, stop)
}

/// Lit `text` à voix haute, après avoir coupé la lecture en cours, et attend la fin. `interrupted` : la lecture a
/// été coupée (par une autre, par l’ouverture du micro ou par « Arrêter »).
pub(super) async fn speak(state: &Arc<AppState>, text: &str, speaker: &Speaker) -> AppResult<Value> {
    speak_with_start(state, text, None, speaker).await
}

/// Comme [`speak`] ; `started` est prévenu quand la voix se fait entendre (mesure de la latence, AP-12).
///
/// Seul chemin de la voix d’Alfred : ce qui se fait entendre s’écrit ici dans son fil, avec son origine (AP-66).
pub(crate) async fn speak_with_start(
    state: &Arc<AppState>,
    text: &str,
    mut started_signal: Option<tokio::sync::oneshot::Sender<()>>,
    speaker: &Speaker,
) -> AppResult<Value> {
    let text: String = text.chars().take(MAX_SPEECH_CHARS).collect();
    if text.trim().is_empty() {
        return Ok(json!({ "interrupted": false }));
    }
    let engine = engine(state).await?;
    // La voix demandée pour cette phrase, ou celle qu’elle avait ; sinon la principale.
    let conversation = speaker.reply.as_deref().unwrap_or_default();
    let wanted = speaker.voice.clone().or_else(|| remembered(conversation, &text));
    if let Some(voice) = wanted.as_deref().filter(|_| !speaker.replay) {
        remember(conversation, &text, voice);
    }
    let voicing = voicing(state, wanted.as_deref());
    let mut events = engine.subscribe();
    engine.stop_speech();
    engine.speak_delta_as(&text, voicing);
    engine.finish_speech();
    let mut started = false;
    let mut failure = None;
    let waited = tokio::time::timeout(MAX_SPEECH, async {
        loop {
            match events.recv().await {
                Ok(VoiceEvent::SpeechStarted) => {
                    if !started {
                        keep_spoken(state, &text, speaker);
                        show_said(state, &text, speaker, true);
                    }
                    started = true;
                    if let Some(signal) = started_signal.take() {
                        let _ = signal.send(());
                    }
                }
                Ok(VoiceEvent::Error { message }) if started => failure = Some(message),
                Ok(VoiceEvent::SpeechFinished { interrupted }) if started => return interrupted,
                Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => return true,
            }
        }
    })
    .await;
    let interrupted = match waited {
        Ok(interrupted) => interrupted,
        Err(_) => {
            engine.stop_speech();
            true
        }
    };
    match failure {
        Some(message) if !interrupted => {
            Err(AppError::new(format!("Lecture impossible : {message}")))
        }
        _ => Ok(json!({ "interrupted": interrupted })),
    }
}

/// La voix d’Alfred joue aussi sur `also` (le micro de réunion, AP-13), ou revient à la seule sortie par défaut.
/// Seule la voix d’Alfred (Qwen, en local) sait choisir sa sortie : une autre voix est refusée avec la raison.
pub(crate) async fn route_speech(state: &Arc<AppState>, also: Option<&str>) -> AppResult<()> {
    if also.is_none() {
        if let Some(engine) = voice().engine.lock().await.as_ref() {
            engine.route_speech(None);
        }
        return Ok(());
    }
    let engine = engine(state).await?;
    if engine.route_speech(also) {
        Ok(())
    } else {
        Err(AppError::new(
            "Pour parler dans la réunion, Alfred a besoin de sa propre voix, installée sur ce poste (Réglages › Voix › Alfred parle).",
        ))
    }
}

pub(super) async fn stop_speaking() -> AppResult<Value> {
    stop_play();
    if let Some(engine) = voice().engine.lock().await.as_ref() {
        engine.stop_speech();
    }
    Ok(Value::Null)
}
