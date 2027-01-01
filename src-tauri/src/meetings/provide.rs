//! Le contrat du domaine (`api`), tenu par son propre code.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde_json::Value;
use tokio::sync::oneshot;

use super::api::{AlfredInMeeting, Followups, Match, Moment, Proposal, Recent, Recording, Unknown, View, Voices};
use super::adapters::store;
use super::importing::why_not_decoded;
use super::known_voices::voice_names;
use super::listening::{start_recording_of, stop_recording_from_pill, Kind};
use super::preferences::transcription_model;
use super::stored::db;
use super::adapters::audio_file;
use super::{alfred, asking, capture, chunker, diarize, followup, naming, recognize, replay};
use crate::ai::api::{Capability, LocalEngine};
use crate::kernel::error::AppResult;
use crate::kernel::ports::Ports;
use crate::kernel::state::AppState;
use crate::voice::api::{Cutter, Gathering, SoundReading};

struct Listening;

impl Recording for Listening {
    fn recording(&self) -> bool {
        alfred::recording()
    }

    fn start_conversation<'a>(&'a self, state: &'a Arc<AppState>, silence_ms: u32) -> BoxFuture<'a, AppResult<Value>> {
        let kind = Kind::Conversation { silence_ms };
        Box::pin(start_recording_of(state, kind, None, None, Vec::new(), capture::open))
    }

    fn stop(&self, state: &AppState) -> AppResult<Value> {
        stop_recording_from_pill(state)
    }

    fn dictation(&self, on: bool) {
        alfred::dictation(on);
    }

    fn note_ask(&self, state: &AppState, meeting: &str, start_ms: u64, agent: &str, ask: &str) -> AppResult<()> {
        store::set_ask(&*db(state)?, meeting, start_ms, agent, ask)
    }
}

impl Gathering for Listening {
    fn recording(&self) -> bool {
        alfred::recording()
    }

    fn dictation(&self, on: bool) {
        alfred::dictation(on);
    }

    fn known_people(&self, state: &AppState) -> AppResult<Vec<String>> {
        voice_names(state)
    }
}

impl SoundReading for Listening {
    fn read_sound(&self, input: &Path, scratch: &Path, rate: u32, each: &mut dyn FnMut(&[f32]) -> bool) -> Result<u64, String> {
        audio_file::import_at(input, scratch, rate, each).map_err(why_not_decoded)
    }

    fn cutter(&self) -> Cutter {
        let mut chunker = chunker::Chunker::new();
        Box::new(move |samples| {
            let chunks = match samples {
                Some(samples) => chunker.push(samples),
                None => chunker.finish().into_iter().collect(),
            };
            chunks.into_iter().map(|chunk| (chunk.start, chunk.end)).collect()
        })
    }

    fn invented(&self, text: &str) -> bool {
        chunker::is_hallucination(text)
    }

    fn transcription_model(&self, state: &AppState) -> AppResult<(String, PathBuf)> {
        transcription_model(state)
    }
}

struct InMeeting;

impl AlfredInMeeting for InMeeting {
    fn recent<'a>(&'a self, state: &'a Arc<AppState>, window: Duration, wait: Duration) -> BoxFuture<'a, AppResult<Recent>> {
        Box::pin(alfred::recent(state, window, wait))
    }

    fn speech_begins(&self, text: &str) -> AppResult<()> {
        alfred::mask_begin(text)
    }

    fn speech_starts(&self, text: &str, headset: bool) -> AppResult<Option<oneshot::Receiver<()>>> {
        if headset { alfred::mask_headset(text).map(Some) } else { alfred::mask_begin(text).map(|()| None) }
    }

    fn speech_heard(&self) {
        alfred::mask_voiced();
    }

    fn speech_ends(&self) {
        alfred::mask_end();
    }
}

struct Speakers;

impl Voices for Speakers {
    fn print(&self, state: &AppState, meeting: &str, track: usize, start_ms: u64, end_ms: u64) -> AppResult<Vec<f32>> {
        recognize::print(state, meeting, track, start_ms, end_ms)
    }

    fn unknown(&self, state: &AppState, meeting: &str, asked: &[Moment]) -> AppResult<Option<Unknown>> {
        asking::unknown(state, meeting, asked)
    }

    fn matched(&self, said: &str, known: &[String]) -> Match {
        asking::matched(said, known)
    }

    fn name_at(&self, state: &AppState, meeting: &str, at: Moment) -> AppResult<Option<String>> {
        asking::name_at(state, meeting, at)
    }

    fn moment_of(&self, state: &AppState, meeting: &str, name: &str) -> AppResult<Option<Moment>> {
        asking::moment_of(state, meeting, name)
    }

    fn is_kept(&self, state: &AppState, name: &str) -> AppResult<bool> {
        asking::is_kept(state, name)
    }

    fn give(&self, state: &AppState, meeting: &str, at: Moment, name: &str) -> AppResult<()> {
        asking::give(state, meeting, at, name)
    }

    fn keep(&self, state: &AppState, meeting: &str, at: Moment, name: &str) -> AppResult<()> {
        asking::keep(state, meeting, at, name)
    }

    fn refuse(&self, state: &AppState, meeting: &str, at: Moment, voice: &str) -> AppResult<()> {
        asking::refuse(state, meeting, at, voice)
    }

    fn undo_naming(&self, state: &AppState, meeting: &str) -> AppResult<()> {
        naming::undo(state, meeting).map(|_| ())
    }

    fn play(&self, state: &Arc<AppState>, meeting: &str, at: Moment) -> AppResult<()> {
        asking::play(state, meeting, at)
    }

    fn give_instead(&self, state: &AppState, meeting: &str, at: Moment, name: &str) -> AppResult<()> {
        recognize::give_instead(state, meeting, at, name)
    }

    fn user_and_others(&self, state: &AppState) -> (Option<Vec<f32>>, Vec<(String, Vec<f32>)>) {
        recognize::split(state)
    }

    fn is_someone_else(&self, state: &AppState, meeting: &str, track: usize, start_ms: u64, end_ms: u64) -> bool {
        recognize::another(state, meeting, track, start_ms, end_ms)
    }
}

struct Suites;

impl Followups for Suites {
    fn card(&self, state: &AppState, meeting: &str) -> Option<View> {
        followup::card(state, meeting)
    }

    fn take(&self, state: &AppState, meeting: &str, checked: &[String]) -> AppResult<Vec<Proposal>> {
        followup::take(state, meeting, checked)
    }
}

struct Computing;

impl LocalEngine for Computing {
    fn capabilities(&self) -> &'static [Capability] {
        &[Capability::Diarization]
    }
    fn ready(&self, state: &AppState, _capability: Capability) -> bool {
        diarize::installed(state)
    }
    fn offer<'a>(&'a self, state: &'a Arc<AppState>, _capability: Capability) -> BoxFuture<'a, AppResult<Value>> {
        let state = state.clone();
        Box::pin(async move { tokio::task::spawn_blocking(move || diarize::model_status(&state)).await.map_err(|_| crate::kernel::error::AppError::new("L’état du modèle n’a pas pu être lu.")) })
    }
    fn download<'a>(&'a self, state: &'a Arc<AppState>, _capability: Capability, _model: &'a str) -> BoxFuture<'a, Option<AppResult<Value>>> {
        Box::pin(async move {
            diarize::download(state.clone());
            Some(Ok(diarize::model_status(state)))
        })
    }
}

/// Donne au reste d’Alfred ce que ce domaine sait faire.
pub fn register(ports: &Ports) {
    crate::voice::api::stops_with(|| {
        replay::stop();
    });
    ports.provide::<dyn Recording>(Arc::new(Listening));
    ports.provide::<dyn Gathering>(Arc::new(Listening));
    ports.provide::<dyn SoundReading>(Arc::new(Listening));
    ports.provide::<dyn AlfredInMeeting>(Arc::new(InMeeting));
    ports.provide::<dyn Voices>(Arc::new(Speakers));
    ports.provide::<dyn Followups>(Arc::new(Suites));
    ports.join::<dyn LocalEngine>(Arc::new(Computing));
}
