//! Importer un fichier audio ou vidéo.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use serde_json::{json, Value};
use tokio::sync::mpsc;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

use super::activity::activity;
use super::adapters::{store, files};
use super::chunker::Chunker;
use super::folder::{dir, audio_path, SAMPLE_RATE};
use super::live::LEVEL;
use super::preferences::{settings, transcription_model_id, local_transcriber};
use super::separating::finish;
use super::status::{changed, set_status};
use super::stored::{db, meeting_of, new_id, default_title};
use super::transcribing::transcribe_chunks;
use super::adapters::audio_file;
use super::{followup, kept_followup, live, providers};

/// Importe un fichier audio ou vidéo : copie décodée en WAV, transcription pendant le décodage, puis voix.
pub(super) async fn import(state: &Arc<AppState>, path: PathBuf, title: Option<String>) -> AppResult<Value> {
    if !files::is_file(&path) {
        return Err(AppError::new(format!("Fichier introuvable : {}.", path.display())));
    }
    let settings = settings(state)?;
    let id = new_id();
    files::create_meeting_folder(dir(state, &id)).await.map_err(|error| AppError::new(format!("Dossier des réunions inaccessible : {error}")))?;
    let titled = title.as_ref().is_some_and(|title| !title.trim().is_empty());
    let title = title
        .filter(|t| !t.trim().is_empty())
        .or_else(|| path.file_stem().map(|stem| stem.to_string_lossy().to_string()))
        .unwrap_or_else(|| default_title(&crate::kernel::i18n::tr("Import")));
    let model = transcription_model_id(state);
    store::create(&*db(state)?, &store::NewMeeting { id: &id, title: title.trim(), source: "import", status: "importing", language: &settings.language, model: &model })?;
    if titled {
        kept_followup::set_titled(&*db(state)?, &id)?;
    }
    activity().busy.insert(id.clone(), 0.0);
    let (sender, receiver) = mpsc::unbounded_channel();
    let transcriber = providers::transcriber(state, &settings.language, || local_transcriber(state, &settings)).await.map(|(t, _)| t);
    let transcription = crate::kernel::blocking::spawn(transcribe_chunks(state.clone(), id.clone(), transcriber, receiver));
    let worker_state = state.clone();
    let worker_id = id.clone();
    crate::kernel::blocking::spawn(async move {
        let state = worker_state.clone();
        let key = worker_id.clone();
        let output = audio_path(&state, &key);
        let decoded = tokio::task::spawn_blocking(move || {
            let mut chunker = Chunker::new();
            let mut last_emit = Instant::now();
            let mut total = 0u64;
            let result = audio_file::import(&path, &output, |samples| {
                total += samples.len() as u64;
                for chunk in chunker.push(samples) {
                    let _ = sender.send(chunk.into());
                }
                if last_emit.elapsed() > Duration::from_millis(500) {
                    last_emit = Instant::now();
                    live::emit(&state, LEVEL, json!({ "id": key, "elapsedMs": total * 1000 / SAMPLE_RATE }));
                }
                !activity().cancelled.contains(&key)
            });
            if let Some(chunk) = chunker.finish() {
                let _ = sender.send(chunk.into());
            }
            result.map_err(why_not_decoded)
        })
        .await
        .unwrap_or_else(|_| Err("import interrompu".into()));
        let state = worker_state;
        match decoded {
            Ok(total) => {
                if let Ok(db) = db(&state) {
                    let _ = store::set_duration(&db, &worker_id, total * 1000 / SAMPLE_RATE);
                }
                set_status(&state, &worker_id, "transcribing", None);
                let _ = transcription.await;
                followup::mark_pending(&state, &worker_id);
                finish(state.clone(), worker_id.clone(), None).await;
                followup::start(&state, &worker_id);
            }
            Err(error) => {
                transcription.abort();
                activity().busy.remove(&worker_id);
                activity().cancelled.remove(&worker_id);
                set_status(&state, &worker_id, "failed", Some(&format!("Import impossible : {error}.")));
            }
        }
    });
    changed(state, &id);
    meeting_of(&*db(state)?, &id)
}

/// Ce qu’on dit d’un son qui ne se décode pas.
pub(super) fn why_not_decoded(cause: audio_file::Cause) -> String {
    use audio_file::Cause;
    match cause {
        Cause::Unreadable(error) => format!("fichier illisible : {error}"),
        Cause::UnknownFormat(error) => crate::kernel::i18n::fr(format!("format non reconnu ({error}) : wav, mp3, m4a, mp4, flac ou ogg")),
        Cause::NoTrack => crate::kernel::i18n::fr("aucune piste audio dans ce fichier").into(),
        Cause::Codec(error) => format!("codec non pris en charge : {error}"),
        Cause::Writing(error) => crate::kernel::i18n::fr(format!("écriture du son impossible : {error}")),
        Cause::Reading(error) => format!("lecture interrompue : {error}"),
        Cause::Decoding(error) => crate::kernel::i18n::fr(format!("décodage impossible : {error}")),
        Cause::Cancelled => crate::kernel::i18n::fr("import annulé").into(),
        Cause::NoSound => crate::kernel::i18n::fr("le fichier ne contient pas de son").into(),
        Cause::Damaged => crate::kernel::i18n::fr("ce fichier est abîmé").into(),
        Cause::Other(error) => error,
    }
}
