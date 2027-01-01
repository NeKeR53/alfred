//! Transcrire au fil de l’eau : chaque morceau est relu dans le WAV, dans l’ordre.

use std::path::Path;
use std::sync::Arc;
use serde_json::json;
use tokio::sync::mpsc;
use crate::kernel::contracts::user::Activity as Signs;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;
use crate::voice::api::{Transcribed, Transcriber};

use super::adapters::store;
use super::folder::{dir, unreadable_sound, SAMPLE_RATE};
use super::items::Item;
use super::live::{CHANGED, SEGMENT};
use super::preferences::language_of;
use super::status::{changed, add_notice};
use super::stored::db;
use super::adapters::audio_file;
use super::{alfred, chunker, diarize, live, replay, words};

/// Le son d’un morceau : sa piste pour un enregistrement, le son entier pour un import.
pub(super) fn read_track(folder: &Path, track: Option<usize>, start: u64, end: u64) -> Result<Vec<f32>, String> {
    match track {
        Some(track) => audio_file::read_channel(&folder.join("tracks.wav"), track, start, end),
        None => audio_file::read_range(&folder.join("audio.wav"), start, end),
    }
    .map_err(unreadable_sound)
}

/// Transcrit les morceaux au fur et à mesure qu’ils arrivent, dans l’ordre. Rend quand le canal se ferme.
pub(super) async fn transcribe_chunks(state: Arc<AppState>, id: String, transcriber: AppResult<Arc<dyn Transcriber>>, mut chunks: mpsc::UnboundedReceiver<Item>) {
    let folder = dir(&state, &id);
    let language = language_of(&state);
    let transcriber = match transcriber {
        Ok(transcriber) => Some(transcriber),
        Err(error) => {
            add_notice(&state, &id, &no_transcription(&error));
            None
        }
    };
    let mut failures = 0;
    while let Some(item) = chunks.recv().await {
        let chunk = match item {
            Item::Audio(chunk) => chunk,
            Item::Mark(done) => {
                let _ = done.send(());
                continue;
            }
            Item::Unsure { from_ms, to_ms } => {
                match db(&state).and_then(|mut db| store::drop_repeats(&mut db, &id, from_ms, to_ms)) {
                    Ok(0) => {}
                    Ok(count) => {
                        diarize::journal(&folder, &format!("{count} passages du micro répétaient la visio avant que l’écho soit reconnu : retirés"));
                        changed(&state, &id);
                    }
                    Err(error) => log::warn!("Réunion {id} : début non revu ({})", error.message),
                }
                continue;
            }
            Item::Said { start_ms, end_ms, text } => {
                said_by_alfred(&state, &id, start_ms, end_ms, &text);
                continue;
            }
        };
        let Some(transcriber) = transcriber.as_ref() else { continue };
        let path = folder.clone();
        let samples = match tokio::task::spawn_blocking(move || read_track(&path, chunk.track, chunk.start, chunk.end)).await {
            Ok(Ok(samples)) => samples,
            _ => continue,
        };
        match transcriber.transcribe_timed(samples).await {
            Ok(heard) if chunker::is_hallucination(&heard.text) || chunker::is_noise(&heard.text, &language, heard.sure) => {}
            Ok(Transcribed { text, words, .. }) => {
                let (start_ms, end_ms) = (chunk.start * 1000 / SAMPLE_RATE, chunk.end * 1000 / SAMPLE_RATE);
                if replay::repeats(&id, start_ms, end_ms, &text) {
                    continue;
                }
                let added = db(&state).and_then(|db| {
                    let idx = store::add_segment(&db, &id, start_ms, end_ms, &text)?;
                    store::set_segment_track(&db, &id, idx, chunk.track)?;
                    store::set_segment_words(&db, &id, idx, &words::placed(&text, words, start_ms))?;
                    Ok(idx)
                });
                if let Ok(idx) = added {
                    live::emit(&state, SEGMENT, json!({ "id": id, "segment": { "idx": idx, "startMs": start_ms, "endMs": end_ms, "text": text, "speaker": null } }));
                    state.port::<dyn Signs>().heard(&id, start_ms, end_ms, chunk.track.unwrap_or(0), &text);
                }
            }
            Err(error) => {
                failures += 1;
                log::warn!("Réunion {id} : morceau non transcrit ({error})");
                if failures == 1 {
                    add_notice(&state, &id, &crate::kernel::i18n::fr(format!("Des passages n’ont pas pu être transcrits : {error}.")));
                }
            }
        }
    }
}

/// La réponse dite par Alfred en réunion (AP-13) : un passage à son nom, poussé à la page avec ses locuteurs.
pub(super) fn said_by_alfred(state: &AppState, id: &str, start_ms: u64, end_ms: u64, text: &str) {
    let added = db(state).and_then(|db| store::add_alfred_segment(&db, id, start_ms, end_ms, text));
    match added {
        Ok(idx) => {
            live::emit(state, SEGMENT, json!({ "id": id, "segment": { "idx": idx, "startMs": start_ms, "endMs": end_ms, "text": text, "speaker": alfred::ALFRED_SPEAKER } }));
            live::emit(state, CHANGED, json!({ "id": id, "speakers": true }));
        }
        Err(error) => log::warn!("Réunion {id} : réponse d’Alfred non écrite ({})", error.message),
    }
}

pub(super) fn no_transcription(error: &AppError) -> String {
    format!("Transcription impossible : {}", error.message)
}
