//! La bibliothèque de voix (AP-169) : des voix enregistrées ou importées, qu’Alfred imite avec Qwen3-TTS.
//!
//! Chaque voix est un fichier `voices/<id>.wav` (mono, 24 kHz, 16 bits) et son texte exact : le clonage en a besoin.
//! L’identifiant est fait par Alfred, jamais un chemin reçu. Un enregistrement ou un import va d’abord dans un
//! brouillon `voices/draft-<id>.wav`, retiré à l’abandon et au démarrage. Tout reste sur cet ordinateur.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde_json::{json, Value};

use super::adapters::disk;
use super::api::{words, Gathering, SoundReading, Speaker, ALFRED};
use super::chosen_voice::{COMPUTER, KOKORO};
use super::failed_voices::told_with;
use super::holder::{owner, LIBRARY_OWNER};
use super::listening::{listen_cancel, listen_end, open_microphone};
use super::preload::reload;
use super::resample::read_wav;
use super::running::EVENT;
use super::settings::{backend_in_use, load_config};
use super::shelf::{dir, file_of, free_name, locked, new_id, stop_play, write_wav, DRAFT, STOP_PLAY};
use super::speaking::speak;
use super::stored::{save_config, stored_config};
use super::voice_sound::{best_passage, check, process, RATE};
use super::{config, LibraryVoice, VoiceConfig};
use crate::ai::api::{Capability, LocalModels};
use crate::kernel::contracts::user::Presence;
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::state::AppState;

#[cfg(test)]
pub use super::api::Wanted;
#[cfg(test)]
use super::api::USUAL;
#[cfg(test)]
use super::api::named;
#[cfg(test)]
use super::chosen_voice::{session_line, voicing, wanted};
#[cfg(test)]
use super::failed_voices::failed;
#[cfg(test)]
use super::voice_sound::{rms, LONGEST, MARGIN};
#[cfg(test)]
use super::voicing::Voicing;

/// Un enregistrement s’arrête seul.
const RECORD_AT_MOST: u64 = 30;
/// Un fichier importé se lit au plus jusque-là.
const IMPORT_AT_MOST: usize = 10 * 60 * RATE as usize;

// --- Le texte et le nom ----------------------------------------------------------------------------------------------

/// Part des mots communs, dans l’ordre, entre deux textes.
fn likeness(expected: &str, heard: &str) -> f32 {
    let (expected, heard) = (words(expected), words(heard));
    let mut row = vec![0usize; heard.len() + 1];
    for word in &expected {
        let mut before = 0;
        for (index, other) in heard.iter().enumerate() {
            let above = row[index + 1];
            row[index + 1] = if word == other { before + 1 } else { above.max(row[index]) };
            before = above;
        }
    }
    row[heard.len()] as f32 / expected.len().max(heard.len()).max(1) as f32
}

/// Le texte gardé d’un brouillon, et `true` si des mots du texte à lire manquent. `expected` : le texte à lire d’un
/// enregistrement guidé ; `heard` : la transcription, absente sans modèle.
pub fn settled_text(expected: Option<&str>, heard: Option<&str>) -> (String, bool) {
    let heard = heard.map(str::trim).filter(|heard| !heard.is_empty());
    match (expected, heard) {
        (Some(expected), Some(heard)) if likeness(expected, heard) < 0.85 => (heard.to_string(), true),
        (Some(expected), _) => (expected.to_string(), false),
        (None, heard) => (heard.unwrap_or_default().to_string(), false),
    }
}

// --- La configuration ------------------------------------------------------------------------------------------------

fn edit<T>(state: &AppState, change: impl FnOnce(&mut VoiceConfig) -> AppResult<T>) -> AppResult<T> {
    let _guard = locked();
    let mut config = stored_config(state)?;
    let done = change(&mut config)?;
    save_config(state, &config)?;
    Ok(done)
}

/// Des réglages reçus de l’interface : la bibliothèque n’a que ses propres commandes.
pub(super) fn keeping_library(state: &AppState, mut config: VoiceConfig) -> AppResult<()> {
    let _guard = locked();
    let stored = stored_config(state)?;
    (config.voices, config.main_voice, config.library_migrated) = (stored.voices, stored.main_voice, stored.library_migrated);
    save_config(state, &config)
}

// --- Les brouillons --------------------------------------------------------------------------------------------------

/// Le fichier d’un brouillon : son identifiant est fait par Alfred, des chiffres hexadécimaux seuls.
fn draft_file(state: &AppState, draft: &str) -> AppResult<PathBuf> {
    let known = draft.len() == 32 && draft.bytes().all(|byte| byte.is_ascii_hexdigit());
    let path = dir(state).join(format!("{DRAFT}{draft}.wav"));
    if !known || !disk::installed(&path) {
        return Err(AppError::new("Cet enregistrement n’existe plus : recommencez."));
    }
    Ok(path)
}

/// Contrôle puis range le son `raw` (mono 24 kHz) dans le brouillon, seul de son espèce.
fn keep_draft(dir: &Path, raw: &[f32]) -> AppResult<Value> {
    let checked = check(raw);
    // Les brouillons d’avant s’en vont.
    disk::sweep(dir, DRAFT);
    let id = uuid::Uuid::new_v4().simple().to_string();
    write_wav(&dir.join(format!("{DRAFT}{id}.wav")), &process(raw))?;
    Ok(json!({ "draft": id, "seconds": checked.seconds, "quality": checked.quality, "warnings": checked.warnings }))
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> AppResult<T> + Send + 'static) -> AppResult<T> {
    tokio::task::spawn_blocking(work).await.map_err(|error| AppError::new(error.to_string()))?
}

/// Un fichier audio de l’ordinateur, mono à 24 kHz.
fn decoded(input: &Path, scratch_dir: &Path, sounds: &dyn SoundReading) -> AppResult<Vec<f32>> {
    let unreadable = |error: String| AppError::new(format!("Fichier audio illisible : {error}."));
    if !disk::installed(input) {
        return Err(AppError::new(format!("Fichier introuvable : {}.", input.display())));
    }
    // Un WAV garde son taux d’origine ; les autres formats passent par le décodeur des réunions.
    let small_wav = input.extension().is_some_and(|end| end.eq_ignore_ascii_case("wav"))
        && disk::size_of(input).is_some_and(|size| size < 60_000_000);
    if small_wav {
        if let Ok(samples) = read_wav(input, RATE) {
            return Ok(samples);
        }
    }
    disk::make_folder(scratch_dir)?;
    let scratch = scratch_dir.join(format!("{DRAFT}decode-{}.wav", uuid::Uuid::new_v4().simple()));
    let mut heard = Vec::new();
    let mut full = false;
    let done = sounds.read_sound(input, &scratch, RATE, &mut |samples| {
        heard.extend_from_slice(samples);
        full = heard.len() >= IMPORT_AT_MOST;
        !full
    });
    disk::discard(&scratch);
    if let Err(error) = done {
        if !full {
            return Err(unreadable(error));
        }
    }
    Ok(heard)
}

fn import(state_dir: &Path, input: &Path, sounds: &dyn SoundReading) -> AppResult<Value> {
    let samples = decoded(input, state_dir, sounds)?;
    keep_draft(state_dir, &samples[best_passage(&samples)])
}

// --- L’enregistrement ------------------------------------------------------------------------------------------------

/// Numéro de l’enregistrement en cours : sa veille ne touche pas au suivant.
static TAKE: AtomicU64 = AtomicU64::new(0);
/// Le brouillon d’un enregistrement arrêté de lui-même, en attente de « stop ».
static FINISHED: Mutex<Option<Value>> = Mutex::new(None);

fn finished() -> std::sync::MutexGuard<'static, Option<Value>> {
    FINISHED.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn record_start(state: &Arc<AppState>) -> AppResult<Value> {
    let presence = state.port::<dyn Presence>();
    if presence.in_meeting_reply() || presence.in_live_conversation() || state.port::<dyn Gathering>().recording() {
        return Err(AppError::new("Une réunion ou une conversation écoute déjà : enregistrez votre voix après."));
    }
    finished().take();
    open_microphone(state, LIBRARY_OWNER, false).await?;
    let take = TAKE.fetch_add(1, Ordering::SeqCst) + 1;
    crate::kernel::blocking::spawn(watch_take(state.clone(), take));
    Ok(Value::Null)
}

/// Pousse le temps de l’enregistrement, et l’arrête à 30 s.
async fn watch_take(state: Arc<AppState>, take: u64) {
    let started = tokio::time::Instant::now();
    loop {
        tokio::time::sleep(Duration::from_millis(250)).await;
        if TAKE.load(Ordering::SeqCst) != take || owner().as_deref() != Some(LIBRARY_OWNER) {
            return;
        }
        let seconds = started.elapsed().as_secs_f32();
        let done = seconds >= RECORD_AT_MOST as f32;
        if done {
            match record_end(&state).await {
                Ok(draft) => *finished() = Some(draft),
                Err(error) => log::warn!("Enregistrement de la voix : {}", error.message),
            }
        }
        state.emit(EVENT, json!({ "type": "recording", "seconds": seconds.min(RECORD_AT_MOST as f32), "done": done }));
        if done {
            return;
        }
    }
}

/// Ferme le micro et range le son dans un brouillon.
async fn record_end(state: &Arc<AppState>) -> AppResult<Value> {
    let heard = listen_end(state, LIBRARY_OWNER).await?;
    let dir = dir(state);
    blocking(move || keep_draft(&dir, heard.samples())).await
}

async fn record_stop(state: &Arc<AppState>) -> AppResult<Value> {
    TAKE.fetch_add(1, Ordering::SeqCst);
    if let Some(draft) = finished().take() {
        return Ok(draft);
    }
    record_end(state).await
}

async fn record_cancel(state: &Arc<AppState>) -> AppResult<Value> {
    TAKE.fetch_add(1, Ordering::SeqCst);
    finished().take();
    listen_cancel(state, LIBRARY_OWNER).await
}

// --- Les commandes ---------------------------------------------------------------------------------------------------

/// La liste des Réglages : les voix, et la principale.
fn list(state: &AppState) -> AppResult<Value> {
    let config = load_config(state)?;
    let main = match backend_in_use(state, &config).as_str() {
        config::TTS_SYSTEM => COMPUTER.to_string(),
        config::TTS_KOKORO => KOKORO.to_string(),
        _ => config.main_voice.clone().unwrap_or_else(|| ALFRED.into()),
    };
    let voices: Vec<Value> = config
        .voices
        .iter()
        .map(|voice| json!({ "id": voice.id, "name": voice.name, "seconds": voice.seconds, "createdAt": voice.created_at }))
        .collect();
    Ok(json!({ "voices": voices, "main": main, "kokoro": config.kokoro_model.is_some() }))
}

fn known(config: &VoiceConfig, id: &str) -> AppResult<usize> {
    config.voices.iter().position(|voice| voice.id == id).ok_or_else(|| AppError::new("Cette voix n’est plus dans la bibliothèque."))
}

fn rename(state: &AppState, id: &str, name: &str) -> AppResult<Value> {
    if name.trim().is_empty() {
        return Err(AppError::new("Donnez un nom à cette voix."));
    }
    edit(state, |config| {
        let at = known(config, id)?;
        config.voices[at].name = free_name(&config.voices, name, Some(id));
        Ok(())
    })?;
    list(state)
}

fn remove(state: &AppState, id: &str) -> AppResult<Value> {
    edit(state, |config| {
        let at = known(config, id)?;
        let voice = config.voices.remove(at);
        if config.main_voice.as_deref() == Some(voice.id.as_str()) {
            config.main_voice = None;
        }
        disk::discard(&file_of(state, &voice.id));
        Ok(())
    })?;
    list(state)
}

/// Garde le brouillon : une voix de plus, ou `id` refaite.
fn add(state: &AppState, draft: &str, name: &str, text: &str, id: Option<&str>) -> AppResult<Value> {
    let source = draft_file(state, draft)?;
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return Err(AppError::new("Écrivez ce que dit l’enregistrement, mot pour mot."));
    }
    let samples = read_wav(&source, RATE).map_err(AppError::new)?;
    let checked = check(&samples);
    if checked.quality == "tooShort" {
        return Err(AppError::new("Cet enregistrement est trop court : parlez au moins 5 secondes."));
    }
    let seconds = samples.len() as f32 / RATE as f32;
    edit(state, |config| {
        let at = id.map(|id| known(config, id)).transpose()?;
        let id = id.map_or_else(new_id, str::to_string);
        if name.trim().is_empty() {
            return Err(AppError::new("Donnez un nom à cette voix."));
        }
        let name = free_name(&config.voices, name, Some(&id));
        disk::keep_as(&source, &file_of(state, &id))?;
        // Refaite : son dernier échec ne compte plus.
        told_with(&id, true);
        let voice = LibraryVoice { id, name, text, seconds, created_at: crate::kernel::clock::now_millis() };
        match at {
            Some(at) => config.voices[at] = voice,
            None => config.voices.push(voice),
        }
        Ok(())
    })?;
    list(state)
}

/// La voix principale. Rien n’est rechargé tant que le moteur reste le même : la voix part avec chaque phrase.
async fn set_main(state: &Arc<AppState>, id: &str) -> AppResult<Value> {
    let before = backend_in_use(state, &load_config(state)?);
    let backend = match id {
        COMPUTER => config::TTS_SYSTEM,
        KOKORO => config::TTS_KOKORO,
        _ => config::TTS_QWEN,
    };
    edit(state, |config| {
        if backend == config::TTS_QWEN {
            config.main_voice = match id {
                ALFRED => None,
                id => Some(config.voices[known(config, id)?].id.clone()),
            };
            // La voix d’Alfred : l’échantillon d’avant la bibliothèque ne la remplace plus.
            config.qwen_reference = None;
        }
        config.tts_backend = backend.into();
        Ok(())
    })?;
    let wish = (backend == config::TTS_QWEN).then_some(config::TTS_QWEN);
    state.port::<dyn LocalModels>().want(state, Capability::Speech, wish)?;
    if backend_in_use(state, &load_config(state)?) != before {
        reload(state).await;
    }
    list(state)
}

async fn draft_play(state: &AppState, draft: &str) -> AppResult<Value> {
    let path = draft_file(state, draft)?;
    STOP_PLAY.store(false, Ordering::SeqCst);
    blocking(move || {
        let samples = read_wav(&path, RATE).map_err(AppError::new)?;
        super::speech_worker::play_clip(&samples, RATE, &STOP_PLAY).map_err(AppError::new)
    })
    .await?;
    Ok(Value::Null)
}

/// Transcrit le brouillon sur cet ordinateur. Sans modèle, le texte à lire (ou un champ vide) reste.
async fn draft_text(state: &Arc<AppState>, draft: &str, expected: Option<String>) -> AppResult<Value> {
    let path = draft_file(state, draft)?;
    let heard = match super::files::transcribe(state, path, LIBRARY_OWNER, draft).await {
        Ok(read) => read["text"].as_str().map(str::to_string),
        Err(error) => {
            log::info!("Brouillon de voix non transcrit : {}", error.message);
            None
        }
    };
    let (text, missing) = settled_text(expected.as_deref(), heard.as_deref());
    Ok(json!({ "text": text, "missing": missing }))
}

/// La phrase d’essai dite avec cette voix : ni trace ni journal.
async fn preview(state: &Arc<AppState>, id: &str, text: &str) -> AppResult<Value> {
    if !matches!(id, ALFRED | COMPUTER | KOKORO) {
        known(&load_config(state)?, id)?;
        if super::speech_model::paths().is_none() {
            return Err(AppError::new("la voix d'Alfred n'est pas installée (Réglages › Voix › Alfred parle)"));
        }
    }
    let speaker = Speaker { voice: Some(id.to_string()), written: true, replay: true, ..Default::default() };
    speak(state, text, &speaker).await
}

pub(super) async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> AppResult<Value> {
    let id = || arg::<String>(args, "id");
    let draft = || arg::<String>(args, "draft");
    match command {
        "list" => list(state),
        "rename" => rename(state, &id()?, &arg::<String>(args, "name")?),
        "main" => set_main(state, &id()?).await,
        "remove" => remove(state, &id()?),
        "preview" => preview(state, &id()?, &arg::<String>(args, "text")?).await,
        "record.start" => record_start(state).await,
        "record.stop" => record_stop(state).await,
        "record.cancel" => record_cancel(state).await,
        "import" => {
            let (dir, path) = (dir(state), PathBuf::from(arg::<String>(args, "path")?));
            let sounds = state.port::<dyn SoundReading>();
            blocking(move || import(&dir, &path, sounds.as_ref())).await
        }
        "add" => {
            let (state, draft, name, text) = (state.clone(), draft()?, arg::<String>(args, "name")?, arg::<String>(args, "text")?);
            let id = opt_arg::<String>(args, "id")?;
            blocking(move || add(&state, &draft, &name, &text, id.as_deref())).await
        }
        "draft.text" => draft_text(state, &draft()?, opt_arg(args, "expected")?).await,
        "draft.play" => draft_play(state, &draft()?).await,
        "draft.discard" => {
            stop_play();
            let dir = dir(state);
            blocking(move || {
                disk::sweep(&dir, DRAFT);
                Ok(Value::Null)
            })
            .await
        }
        other => Err(AppError::new(format!("Commande de voix inconnue : {other}."))),
    }
}

#[cfg(test)]
#[path = "library_tests.rs"]
pub(crate) mod tests;
