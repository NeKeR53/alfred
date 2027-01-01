//! L’écoute : qui prend le micro d’Alfred, ce qu’il entend, à qui il le rend.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::api::PILL_OWNER;
use super::capture::CaptureSink;
use super::engine::VoiceEngine;
use super::holder::{claim, describe, owner, set_owner};
use super::messages::{mute_error, voice_error};
use super::names;
use super::running::{engine, EVENT};
use super::settings::effective_config;
use super::voice_sound::RATE;
use super::VoiceError;
use crate::kernel::contracts::user::Attention;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

/// Refus d’ouvrir le micro quand l’utilisateur a bloqué la dictée.
pub(super) const DICTATION_BLOCKED: &str = "La dictée est bloquée (Réglages › Voix).";

/// Relit les noms à savoir écrire, en arrière-plan : le micro s’ouvre sans les attendre, et la phrase se transcrit plus
/// tard, quand ils sont là.
fn refresh_names(state: &Arc<AppState>, engine: &Arc<VoiceEngine>) {
    let (state, engine) = (state.clone(), engine.clone());
    tokio::task::spawn_blocking(move || engine.set_names(names::known(&state)));
}

/// Un micro ouvert donne du son tout de suite ; un casque Bluetooth met deux ou trois secondes à passer en appel.
const MUTE_AFTER: Duration = Duration::from_secs(4);

/// Numéro de l’appui en cours : la veille d’un appui fini ne touche pas au suivant.
static PRESS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Ouvre le micro pour `who`, tout de suite : le modèle de dictée se charge pendant que l’utilisateur parle, et la
/// transcription l’attend. Seule l’absence du modèle, connue sans rien charger, empêche l’ouverture.
pub(crate) async fn listen_start(state: &Arc<AppState>, who: &str) -> AppResult<Value> {
    open_microphone(state, who, true).await
}

/// Ouvre le micro pour `who`. `dictating` : ce qui se dit sera transcrit au fil de l’eau, par le modèle de dictée.
pub(super) async fn open_microphone(state: &Arc<AppState>, who: &str, dictating: bool) -> AppResult<Value> {
    if !effective_config(state)?.dictation {
        return Err(AppError::new(DICTATION_BLOCKED));
    }
    match owner() {
        Some(current) if current == who => return Ok(Value::Null),
        Some(current) => {
            return Err(AppError::new(format!(
                "Le micro est déjà utilisé par {}.",
                describe(&current)
            )))
        }
        None => {}
    }
    let engine = engine(state).await?;
    if dictating {
        engine.check_dictation().map_err(voice_error)?;
        refresh_names(state, &engine);
    }
    claim(state, who)?;
    let opened = if dictating { engine.press().await } else { engine.record(RATE).await };
    if let Err(error) = opened {
        set_owner(state, None);
        return Err(voice_error(error));
    }
    if !dictating {
        return Ok(Value::Null);
    }
    let press = PRESS.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    crate::kernel::blocking::spawn(watch_press(state.clone(), engine, who.to_string(), press));
    Ok(Value::Null)
}

/// Veille un appui : le modèle qui ne se charge pas et le micro muet se disent pendant l’écoute, pas après.
async fn watch_press(state: Arc<AppState>, engine: Arc<VoiceEngine>, who: String, press: u64) {
    let current = || PRESS.load(std::sync::atomic::Ordering::SeqCst) == press && owner().as_deref() == Some(who.as_str());
    // Une tâche à part : relâcher la touche ne coupe pas le chargement, que la transcription attend.
    let warming = crate::kernel::blocking::spawn({
        let engine = engine.clone();
        async move { engine.warm_up().await }
    });
    let loading = async {
        match warming.await.unwrap_or(Ok(())) {
            Ok(()) | Err(VoiceError::Closed) => std::future::pending().await,
            // Une page l’apprend par sa transcription en direct, qui échoue de même.
            Err(_) if who != PILL_OWNER => std::future::pending().await,
            Err(error) => voice_error(error),
        }
    };
    let mute = async {
        tokio::time::sleep(MUTE_AFTER).await;
        if engine.hears().await == Some(false) { Some(mute_error()) } else { None }
    };
    tokio::pin!(loading, mute);
    let mut listened = false;
    let mut poll = tokio::time::interval(Duration::from_millis(250));
    let error = loop {
        tokio::select! {
            error = &mut loading => break error,
            heard = &mut mute, if !listened => match heard {
                Some(error) => break error,
                None => listened = true,
            },
            _ = poll.tick() => if !current() { return },
        }
    };
    if !current() {
        return;
    }
    log::warn!("Dictée : {}", error.message);
    if who == PILL_OWNER {
        state.port::<dyn Attention>().dictation_failed(&state, &error.message).await;
    } else {
        // La page garde son écoute : elle la ferme elle-même, et la panne se dit.
        let mut value = json!({ "type": "error", "message": error.message });
        crate::kernel::i18n::translate_fields(&mut value, &["message"]);
        state.emit(EVENT, value);
    }
}

fn ensure_owner(who: &str) -> AppResult<()> {
    match owner() {
        Some(current) if current == who => Ok(()),
        Some(current) => Err(AppError::new(format!(
            "Le micro est utilisé par {}.",
            describe(&current)
        ))),
        None => Err(AppError::new("Aucune écoute n’est en cours.")),
    }
}

/// Le son de la dictée de `who`, à suivre sans le vider ; `None` tant que son micro n’est pas ouvert.
pub(crate) async fn listen_sink(state: &Arc<AppState>, who: &str) -> Option<CaptureSink> {
    if owner().as_deref() != Some(who) {
        return None;
    }
    engine(state).await.ok()?.listening_sink().await
}

pub(crate) async fn listen_stop(state: &Arc<AppState>, who: &str) -> AppResult<Value> {
    let text = listen_end(state, who).await?.text().await?;
    Ok(json!({ "text": text }))
}

/// Le son d’un appui fini, micro déjà fermé.
pub(crate) struct Heard {
    engine: Arc<VoiceEngine>,
    samples: Vec<f32>,
}

impl Heard {
    /// Le son lui-même : 16 kHz pour une dictée, [`RATE`] pour un enregistrement de voix.
    pub(crate) fn samples(&self) -> &[f32] {
        &self.samples
    }

    /// Le texte dit ; attend le chargement du modèle s’il n’est pas fini.
    pub(crate) async fn text(self) -> AppResult<String> {
        self.engine.finish(self.samples).await.map_err(voice_error)
    }
}

/// Ferme le micro et le rend, sans attendre la transcription.
pub(crate) async fn listen_end(state: &Arc<AppState>, who: &str) -> AppResult<Heard> {
    ensure_owner(who)?;
    let engine = engine(state).await?;
    let samples = engine.end_listening().await;
    set_owner(state, None);
    Ok(Heard { engine, samples: samples.map_err(voice_error)? })
}

pub(crate) async fn listen_cancel(state: &Arc<AppState>, who: &str) -> AppResult<Value> {
    if owner().as_deref() != Some(who) {
        return Ok(Value::Null);
    }
    engine(state).await?.cancel().await;
    set_owner(state, None);
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owners_are_named_for_the_user() {
        assert_eq!(describe("agent"), "la page Agent");
        assert_eq!(describe("page:notes/liste"), "la page notes/liste");
    }
}
