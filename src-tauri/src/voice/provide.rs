//! Le contrat du domaine (`api`), tenu par son propre code.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use serde_json::{json, Value};
use tokio::sync::oneshot;

use super::api::*;
use super::{chosen_voice, dictation_models, failed_voices, reply};
use crate::ai::api::{Capability, LocalEngine};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::ports::Ports;
use crate::kernel::state::AppState;

struct Speaking;
struct Quieting;
struct Listening;
struct Models;
struct Library;

impl Speech for Speaking {
    fn say_at_the_end(&self, conversation: &str, phrase: String, voice: Option<&str>) {
        reply::say_at_the_end(conversation, phrase, voice);
    }

    fn turn_phrase(&self, conversation: &str, since: i64, text: &str, question: Option<&str>, origin: Origin) -> Option<String> {
        reply::phrase(conversation, since, text, question, origin)
    }

    fn replier(&self, state: &AppState, conversation: &str, text: &str, since: i64) -> Speaker {
        Speaker::of_reply(state, conversation).written_in(state, text, since)
    }

    fn say_in_turn<'a>(&'a self, state: &'a Arc<AppState>, phrase: &'a str, asked: bool, speaker: &'a Speaker) -> BoxFuture<'a, AppResult<bool>> {
        Box::pin(reply::say_in_turn(state, phrase, asked, speaker))
    }

    fn say_in_conversation<'a>(&'a self, state: &'a Arc<AppState>, phrase: &'a str, started: oneshot::Sender<()>) -> BoxFuture<'a, AppResult<bool>> {
        Box::pin(reply::say_in_conversation(state, phrase, started))
    }

    fn say_live<'a>(&'a self, state: &'a Arc<AppState>, phrase: &'a str, started: oneshot::Sender<()>) -> BoxFuture<'a, AppResult<()>> {
        Box::pin(reply::say_live(state, phrase, started))
    }

    fn tell<'a>(&'a self, state: &'a Arc<AppState>, phrase: &'a str, speaker: &'a Speaker, started: oneshot::Sender<()>) -> BoxFuture<'a, Told> {
        Box::pin(reply::tell(state, phrase, speaker, started))
    }

    fn remember_speaker(&self, phrase: &str, speaker: Speaker) {
        reply::remember_speaker(phrase, speaker);
    }

    fn meeting_voice(&self) -> MeetingVoice {
        super::meeting_mic::voice()
    }

    fn route<'a>(&'a self, state: &'a Arc<AppState>, also: Option<&'a str>) -> BoxFuture<'a, AppResult<()>> {
        Box::pin(super::speaking::route_speech(state, also))
    }

    fn play_clip(&self, samples: &[f32], rate: u32, stop: &AtomicBool) -> Result<(), String> {
        super::speaking::play_clip(samples, rate, stop)
    }
}

impl Silencing for Quieting {
    fn stop(&self) -> BoxFuture<'_, ()> {
        Box::pin(reply::stop())
    }

    fn hush(&self) -> BoxFuture<'_, ()> {
        Box::pin(reply::hush())
    }

    fn hush_now(&self) {
        reply::hush_now();
    }

    fn speaking(&self) -> bool {
        reply::speaking()
    }

    fn muted(&self) -> Option<Hush> {
        reply::muted()
    }

    fn reads_typed(&self, state: &AppState) -> bool {
        reply::reads_typed(state)
    }
}

impl Microphone for Listening {
    fn listen<'a>(&'a self, state: &'a Arc<AppState>, who: &'a str) -> BoxFuture<'a, AppResult<()>> {
        Box::pin(async move { super::listening::listen_start(state, who).await.map(|_| ()) })
    }

    fn ear<'a>(&'a self, state: &'a Arc<AppState>, who: &'a str) -> BoxFuture<'a, Option<Ear>> {
        Box::pin(async move {
            let sink = super::listening::listen_sink(state, who).await?;
            Some(Ear(Box::new(move |from| sink.since(from))))
        })
    }

    fn finish<'a>(&'a self, state: &'a Arc<AppState>, who: &'a str) -> BoxFuture<'a, AppResult<Heard>> {
        Box::pin(async move {
            let heard = super::listening::listen_end(state, who).await?;
            Ok(Heard(Box::new(move || Box::pin(heard.text()))))
        })
    }

    fn cancel<'a>(&'a self, state: &'a Arc<AppState>, who: &'a str) -> BoxFuture<'a, AppResult<()>> {
        Box::pin(async move { super::listening::listen_cancel(state, who).await.map(|_| ()) })
    }

    fn in_call(&self) -> BoxFuture<'_, bool> {
        Box::pin(async { super::elsewhere::now().await.call })
    }

    fn headset(&self) -> bool {
        super::output::headset()
    }
}

impl Dictation for Models {
    fn choice(&self, state: &AppState) -> AppResult<DictationChoice> {
        super::settings::dictation_choice(state)
    }

    fn model(&self, id: &str) -> Option<Model> {
        dictation_models::find(id).map(|level| Model { id: level.id, label: level.label, path: level.path() })
    }

    fn chosen(&self, state: &AppState) -> AppResult<bool> {
        let config = super::settings::load_config(state)?;
        Ok(config.whisper_level.is_some() || !config.whisper_model.as_os_str().is_empty())
    }

    fn keep(&self, state: &AppState, id: &str) -> AppResult<()> {
        let mut config = super::settings::load_config(state)?;
        config.whisper_level = Some(id.to_string());
        super::stored::save_config(state, &config)
    }

    fn levels(&self, state: &AppState, current: &str) -> AppResult<Value> {
        let config = super::settings::load_config(state)?;
        Ok(dictation_models::status(Some(current), &config.whisper_model))
    }

    fn download(&self, state: &Arc<AppState>, id: &str, done: Downloaded) -> AppResult<()> {
        dictation_models::download(state.clone(), id, done)
    }

    fn use_model<'a>(&'a self, state: &'a Arc<AppState>, id: &'a str) -> BoxFuture<'a, AppResult<()>> {
        Box::pin(async move { super::whisper::use_whisper_level(state, id).await.map(|_| ()) })
    }

    fn transcriber(&self, state: &AppState, model: PathBuf, language: &str) -> AppResult<Arc<dyn Transcriber>> {
        super::files::own_transcriber(state, model, language)
    }
}

impl Voices for Library {
    fn wanted(&self, state: &AppState, said: &str) -> Wanted {
        chosen_voice::wanted(state, said)
    }

    fn failed(&self, id: &str) -> bool {
        failed_voices::failed(id)
    }

    fn session_line(&self, state: &AppState) -> Option<String> {
        chosen_voice::session_line(state)
    }

    fn library(&self, state: &AppState) -> AppResult<Vec<LibraryVoice>> {
        Ok(super::settings::load_config(state)?.voices)
    }
}

async fn run(state: &Arc<AppState>, command: &str, args: Value) -> AppResult<Value> {
    super::commands::handle(state, command, &args).await.unwrap_or_else(|| Err(AppError::new(format!("Commande {command} inconnue."))))
}

/// La voix d’Alfred : ce qui sert, ce qu’il lui faut, son téléchargement et les fichiers Kokoro indiqués.
async fn speech_offer(state: &Arc<AppState>) -> AppResult<Value> {
    let status = run(state, "voice.status", Value::Null).await?;
    let config = super::settings::load_config(state)?;
    Ok(json!({
        "installed": status["qwenInstalled"],
        "download": status["qwenDownload"],
        // Sans la carte graphique qu’il lui faut, la voix d’Alfred parle trop tard : la voix du système est conseillée.
        "fits": super::fits_alfred_voice(),
        "backend": super::settings::backend_in_use(state, &config),
        "bytes": super::speech_model::BYTES,
        "kokoro": { "python": config.kokoro_python, "model": config.kokoro_model, "voices": config.kokoro_voices },
    }))
}

impl LocalEngine for Models {
    fn capabilities(&self) -> &'static [Capability] {
        &[Capability::Transcription, Capability::Speech]
    }
    fn ready(&self, state: &AppState, capability: Capability) -> bool {
        // La voix du système parle toujours.
        capability == Capability::Speech || super::settings::dictation_ready(state)
    }
    fn offer<'a>(&'a self, state: &'a Arc<AppState>, capability: Capability) -> BoxFuture<'a, AppResult<Value>> {
        Box::pin(async move {
            match capability {
                Capability::Speech => speech_offer(state).await,
                _ => run(state, "voice.whisper.levels", Value::Null).await,
            }
        })
    }
    fn model_name(&self, state: &AppState, capability: Capability, wanted: Option<&str>) -> Option<String> {
        if capability != Capability::Transcription {
            return None;
        }
        wanted.and_then(|id| dictation_models::find(id).map(|level| level.label.to_string())).or_else(|| super::settings::dictation_choice(state).ok().map(|choice| choice.label))
    }
    fn serve<'a>(&'a self, state: &'a Arc<AppState>, capability: Capability, model: &'a str) -> BoxFuture<'a, AppResult<()>> {
        Box::pin(async move {
            if capability == Capability::Speech {
                let mut config = serde_json::to_value(super::settings::load_config(state)?)?;
                config["ttsBackend"] = json!(model);
                run(state, "voice.settings.set", json!({ "config": config })).await?;
            } else {
                run(state, "voice.whisper.use", json!({ "level": model })).await?;
            }
            Ok(())
        })
    }
    fn serve_file<'a>(&'a self, state: &'a Arc<AppState>, _capability: Capability, path: &'a str) -> BoxFuture<'a, AppResult<()>> {
        Box::pin(async move {
            // La voix lue est celle qui sert : la rendre telle quelle ne choisit pas la voix d’Alfred à la place de l’utilisateur.
            let mut config = run(state, "voice.settings.get", json!({})).await?;
            config["whisperLevel"] = Value::Null;
            config["whisperModel"] = json!(path.trim());
            run(state, "voice.settings.set", json!({ "config": config })).await?;
            Ok(())
        })
    }
    fn download<'a>(&'a self, state: &'a Arc<AppState>, capability: Capability, model: &'a str) -> BoxFuture<'a, Option<AppResult<Value>>> {
        Box::pin(async move {
            match capability {
                Capability::Speech => super::commands::handle(state, "voice.qwen.install", &Value::Null).await,
                _ => super::commands::handle(state, "voice.whisper.download", &json!({ "level": model })).await,
            }
        })
    }
    fn remove<'a>(&'a self, state: &'a Arc<AppState>, capability: Capability, model: &'a str) -> BoxFuture<'a, Option<AppResult<Value>>> {
        Box::pin(async move {
            if capability != Capability::Transcription {
                return None;
            }
            super::commands::handle(state, "voice.whisper.remove", &json!({ "level": model })).await
        })
    }
    fn provider_changed<'a>(&'a self, state: &'a Arc<AppState>, _capability: Capability) -> BoxFuture<'a, ()> {
        Box::pin(super::preload::reload(state))
    }
}

/// Donne au reste d’Alfred ce que ce domaine sait faire.
pub fn register(ports: &Ports) {
    ports.provide::<dyn Speech>(Arc::new(Speaking));
    ports.provide::<dyn Silencing>(Arc::new(Quieting));
    ports.provide::<dyn Microphone>(Arc::new(Listening));
    ports.provide::<dyn Dictation>(Arc::new(Models));
    ports.join::<dyn LocalEngine>(Arc::new(Models));
    ports.provide::<dyn Voices>(Arc::new(Library));
}
