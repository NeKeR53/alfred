//! Le contrat du domaine (`api`), tenu par son propre code.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use serde_json::Value;
use tokio::sync::oneshot;

use super::api::*;
use super::{dictation_models, library, reply};
use crate::error::AppResult;
use crate::ports::Ports;
use crate::state::AppState;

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
        Box::pin(super::route_speech(state, also))
    }

    fn play_clip(&self, samples: &[f32], rate: u32, stop: &AtomicBool) -> Result<(), String> {
        super::play_clip(samples, rate, stop)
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
    fn present(&self) -> bool {
        true
    }

    fn listen<'a>(&'a self, state: &'a Arc<AppState>, who: &'a str) -> BoxFuture<'a, AppResult<()>> {
        Box::pin(async move { super::listen_start(state, who).await.map(|_| ()) })
    }

    fn ear<'a>(&'a self, state: &'a Arc<AppState>, who: &'a str) -> BoxFuture<'a, Option<Ear>> {
        Box::pin(async move {
            let sink = super::listen_sink(state, who).await?;
            Some(Ear(Box::new(move |from| sink.since(from))))
        })
    }

    fn finish<'a>(&'a self, state: &'a Arc<AppState>, who: &'a str) -> BoxFuture<'a, AppResult<Heard>> {
        Box::pin(async move {
            let heard = super::listen_end(state, who).await?;
            Ok(Heard(Box::new(move || Box::pin(heard.text()))))
        })
    }

    fn cancel<'a>(&'a self, state: &'a Arc<AppState>, who: &'a str) -> BoxFuture<'a, AppResult<()>> {
        Box::pin(async move { super::listen_cancel(state, who).await.map(|_| ()) })
    }

    fn in_call(&self) -> BoxFuture<'_, bool> {
        Box::pin(async { super::elsewhere::now().await.call })
    }

    fn headset(&self) -> bool {
        super::output::headset()
    }
}

impl Dictation for Models {
    fn command<'a>(&'a self, state: &'a Arc<AppState>, command: &'a str, args: &'a Value) -> BoxFuture<'a, Option<AppResult<Value>>> {
        Box::pin(super::handle(state, command, args))
    }

    fn settings(&self, state: &AppState) -> AppResult<Value> {
        Ok(serde_json::to_value(super::load_config(state)?)?)
    }

    fn speech_setup(&self, state: &AppState) -> AppResult<SpeechSetup> {
        let config = super::load_config(state)?;
        Ok(SpeechSetup {
            fits: super::fits_alfred_voice(),
            backend: super::backend_in_use(state, &config),
            bytes: super::speech_model::BYTES,
            kokoro_python: config.kokoro_python,
            kokoro_model: config.kokoro_model,
            kokoro_voices: config.kokoro_voices,
        })
    }

    fn ready(&self, state: &AppState) -> bool {
        super::dictation_ready(state)
    }

    fn choice(&self, state: &AppState) -> AppResult<DictationChoice> {
        super::dictation_choice(state)
    }

    fn model(&self, id: &str) -> Option<Model> {
        dictation_models::find(id).map(|level| Model { id: level.id, label: level.label, path: level.path() })
    }

    fn chosen(&self, state: &AppState) -> AppResult<bool> {
        let config = super::load_config(state)?;
        Ok(config.whisper_level.is_some() || !config.whisper_model.as_os_str().is_empty())
    }

    fn keep(&self, state: &AppState, id: &str) -> AppResult<()> {
        let mut config = super::load_config(state)?;
        config.whisper_level = Some(id.to_string());
        super::save_config(state, &config)
    }

    fn levels(&self, state: &AppState, current: &str) -> AppResult<Value> {
        let config = super::load_config(state)?;
        Ok(dictation_models::status(Some(current), &config.whisper_model))
    }

    fn download(&self, state: &Arc<AppState>, id: &str, done: Downloaded) -> AppResult<()> {
        dictation_models::download(state.clone(), id, done)
    }

    fn use_model<'a>(&'a self, state: &'a Arc<AppState>, id: &'a str) -> BoxFuture<'a, AppResult<()>> {
        Box::pin(async move { super::use_whisper_level(state, id).await.map(|_| ()) })
    }

    fn reload<'a>(&'a self, state: &'a Arc<AppState>) -> BoxFuture<'a, ()> {
        Box::pin(super::reload(state))
    }

    fn transcriber(&self, state: &AppState, model: PathBuf, language: &str) -> AppResult<Arc<dyn Transcriber>> {
        super::files::own_transcriber(state, model, language)
    }

    #[cfg(test)]
    fn built_transcriber(&self, state: &AppState, model: PathBuf, language: &str, program: PathBuf) -> Arc<dyn Transcriber> {
        let config = super::VoiceConfig { whisper_model: model, language: language.to_string(), ..Default::default() };
        let dictation = super::dictation::LocalDictation::of_the_built_app(&config, program);
        dictation.set_names(super::names::known(state));
        Arc::new(dictation)
    }
}

impl Voices for Library {
    fn wanted(&self, state: &AppState, said: &str) -> Wanted {
        library::wanted(state, said)
    }

    fn failed(&self, id: &str) -> bool {
        library::failed(id)
    }

    fn session_line(&self, state: &AppState) -> Option<String> {
        library::session_line(state)
    }

    fn library(&self, state: &AppState) -> AppResult<Vec<LibraryVoice>> {
        Ok(super::load_config(state)?.voices)
    }
}

/// Donne au reste d’Alfred ce que ce domaine sait faire.
pub fn register(ports: &Ports) {
    ports.provide::<dyn Speech>(Arc::new(Speaking));
    ports.provide::<dyn Silencing>(Arc::new(Quieting));
    ports.provide::<dyn Microphone>(Arc::new(Listening));
    ports.provide::<dyn Dictation>(Arc::new(Models));
    ports.provide::<dyn Voices>(Arc::new(Library));
}
