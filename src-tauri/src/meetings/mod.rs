//! Réunions : enregistrer (micro et son du système) ou importer un fichier audio ou vidéo, transcrire au fil de
//! l’eau, séparer et nommer les voix, garder le compte rendu, exporter et chercher.
//!
//! **Chemin de chargement** : la liste et une réunion se lisent dans la base d’Alfred (rapide, sur un fil bloquant).
//! L’enregistrement part dès que le micro répond ; le son du système, la transcription et la séparation des voix se
//! préparent puis tournent en tâches de fond ; la page suit leurs
//! événements : `meetings:changed` (une réunion change d’état), `meetings:segment` (un passage transcrit),
//! `meetings:level` (niveaux du micro et du système, 10 fois par seconde). Une panne du transcripteur ou de la
//! séparation des voix n’arrête pas l’enregistrement : la réunion garde son son et dit ce qui a manqué.
//!
//! **Mémoire bornée** : le son va dans un WAV écrit au fil de l’eau ; le découpeur ne garde que des niveaux ; la
//! transcription relit chaque morceau (25 s au plus) dans le fichier.

pub mod alfred;
pub mod asking;
pub mod audio_file;
pub mod capture;
pub mod chunker;
pub mod cutter;
pub mod diarize;
pub mod echo;
pub mod followup;
pub mod identity;
pub mod live;
pub mod naming;
mod people;
pub(crate) use people::REJOIN;
pub mod replay;
pub mod providers;
pub mod scrub;
pub mod store;
pub mod words;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::mpsc;

use crate::ai_providers::Capability;
use crate::error::{arg, opt_arg, AppError, AppResult};
use crate::permissions::Subject;
use crate::state::AppState;
use crate::voice::stt::{Transcribed, Transcriber, Word};

use alfred::Item;
use chunker::Chunker;
use providers::Diarization;

const SETTING: &str = "meetings";
pub const CHANGED: &str = "meetings:changed";
pub const SEGMENT: &str = "meetings:segment";
pub const LEVEL: &str = "meetings:level";
/// Une voix enregistrée est reconnue au-dessus de cette similarité cosinus avec l’empreinte d’un locuteur.
pub const VOICE_MATCH: f32 = 0.6;
/// Seuil de reconnaissance quand l’utilisateur a dit qui est présent : on ne compare qu’à ces voix-là, avec moins de
/// risque de confondre deux personnes, donc on peut accepter une empreinte un peu plus éloignée (autre micro, autre
/// pièce, écho des haut-parleurs).
pub const EXPECTED_VOICE_MATCH: f32 = 0.5;
const SAMPLE_RATE: u64 = 16_000;

// ---------------------------------------------------------------------------------------------------------------
// Réglages
// ---------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Ancien modèle propre aux réunions, seulement relu pour être repris (`settings`). Le modèle local de
    /// transcription est maintenant celui de Réglages → Modèles d’IA, le même pour la dictée et les réunions.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// Langue parlée (`fr`, `en`… ; `auto` : détectée).
    pub language: String,
    /// Enregistrer aussi le son du système (les autres participants d’une visio).
    pub system_audio: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { model: String::new(), language: "fr".into(), system_audio: true }
    }
}

#[track_caller]

fn db(state: &AppState) -> AppResult<crate::held::Guard<'_, rusqlite::Connection>> {
    state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))
}

/// Les réglages des réunions. Un ancien modèle propre aux réunions est repris une fois comme modèle de transcription
/// d’Alfred, si aucun n’était choisi (sinon le choix de Modèles d’IA l’emporte), puis oublié.
pub fn settings(state: &AppState) -> AppResult<Settings> {
    let mut settings: Settings =
        crate::app_db::get_setting(&*db(state)?, SETTING)?.and_then(|value| serde_json::from_value(value).ok()).unwrap_or_default();
    if !settings.model.is_empty() {
        adopt_legacy_model(state, &settings.model)?;
        settings.model.clear();
        save_settings(state, &settings)?;
    }
    Ok(settings)
}

fn adopt_legacy_model(state: &AppState, model: &str) -> AppResult<()> {
    let Some(level) = crate::voice::dictation_models::find(model) else { return Ok(()) };
    let mut config = crate::voice::load_config(state)?;
    let chosen = config.whisper_level.is_some() || !config.whisper_model.as_os_str().is_empty();
    if chosen || crate::ai_local::read_wanted(state, Capability::Transcription).is_some() {
        return Ok(());
    }
    if level.path().is_some() {
        config.whisper_level = Some(level.id.to_string());
        crate::voice::save_config(state, &config)
    } else {
        crate::ai_local::write_wanted(state, Capability::Transcription, Some(level.id))
    }
}

fn save_settings(state: &AppState, settings: &Settings) -> AppResult<()> {
    let settings = Settings { model: String::new(), ..settings.clone() };
    crate::app_db::set_setting(&*db(state)?, SETTING, &serde_json::to_value(settings)?)
}

/// Les modèles de transcription (téléchargés ou non) et celui de la séparation des voix.
///
/// Le modèle de transcription est celui de Réglages → Modèles d’IA (`settings.model` : celui choisi, même s’il manque
/// encore) : le changer ici le change aussi pour la dictée.
fn models(state: &AppState) -> AppResult<Value> {
    let settings = settings(state)?;
    let chosen = crate::ai_local::read_wanted(state, Capability::Transcription)
        .or_else(|| crate::voice::dictation_choice(state).ok().and_then(|choice| choice.id))
        .unwrap_or_default();
    let config = crate::voice::load_config(state)?;
    // Le modèle conseillé est celui d’Alfred pour toute la transcription : pas un autre propre aux réunions.
    let transcription = crate::voice::dictation_models::status(Some(&chosen), &config.whisper_model);
    let mut shown = serde_json::to_value(&settings)?;
    shown["model"] = json!(chosen);
    Ok(json!({ "settings": shown, "transcription": transcription, "diarization": diarize::model_status(state) }))
}

/// Le modèle de transcription local qui sert, et son fichier. Un modèle choisi qui manque est nommé, avec où le
/// télécharger ; jamais un autre modèle à sa place.
pub(crate) fn transcription_model(state: &AppState) -> AppResult<(String, PathBuf)> {
    let wanted = crate::ai_local::read_wanted(state, Capability::Transcription);
    let missing = |id: &str| {
        let label = crate::voice::dictation_models::find(id).map_or(id, |level| level.label);
        AppError::new(crate::voice::missing_model_message(label))
    };
    match crate::voice::dictation_choice(state) {
        Ok(crate::voice::DictationChoice { path: Some(path), id, label }) => Ok((id.unwrap_or(label), path)),
        Ok(choice) => Err(wanted.as_deref().map_or_else(|| AppError::new(crate::voice::missing_model_message(&choice.label)), missing)),
        Err(error) => Err(wanted.as_deref().map_or(error, missing)),
    }
}

/// L’identifiant du modèle local retenu pour une réunion (gardé avec elle), vide s’il n’y en a pas.
fn transcription_model_id(state: &AppState) -> String {
    transcription_model(state).map(|(id, _)| id).unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------------------------
// Dossier et fichiers d’une réunion
// ---------------------------------------------------------------------------------------------------------------

fn dir(state: &AppState, id: &str) -> PathBuf {
    state.data_dir.join("meetings").join(id)
}

pub fn audio_path(state: &AppState, id: &str) -> PathBuf {
    dir(state, id).join("audio.wav")
}

fn valid_id(id: &str) -> AppResult<()> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(store::not_found());
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------
// Activité : enregistrement et traitements en cours
// ---------------------------------------------------------------------------------------------------------------

#[derive(Default)]
struct Activity {
    /// La réunion en cours d’enregistrement, et de quoi l’arrêter.
    recording: Option<(String, Arc<AtomicBool>)>,
    /// Réunions en cours de traitement (transcription, import, séparation des voix), et leur avancement.
    busy: std::collections::HashMap<String, f32>,
    /// Imports à annuler.
    cancelled: std::collections::HashSet<String>,
}

#[track_caller]
fn activity() -> crate::held::Guard<'static, Activity> {
    activity_lock().lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn activity_lock() -> &'static crate::held::Mutex<Activity> {
    static ACTIVITY: OnceLock<crate::held::Mutex<Activity>> = OnceLock::new();
    ACTIVITY.get_or_init(|| crate::held::Mutex::new("réunions", Activity::default()))
}

/// Gel d’essai (copie isolée, AP-185) : le tenir sans le rendre.
pub(crate) fn freeze() -> ! {
    let _activity = activity_lock().lock();
    crate::watchman::forever()
}

/// Pris, et d’où (gardien des verrous, AP-185) ? Sans l’attendre.
pub(crate) fn taken() -> Option<crate::held::Taken> {
    activity_lock().taken()
}

fn changed(state: &AppState, id: &str) {
    live::emit(state, CHANGED, json!({ "id": id }));
    crate::pill::voices::follow(state, id);
}

fn set_status(state: &AppState, id: &str, status: &str, error: Option<&str>) {
    if let Ok(db) = db(state) {
        let _ = store::set_status(&db, id, status, error);
    }
    changed(state, id);
}

fn add_notice(state: &AppState, id: &str, notice: &str) {
    if let Ok(db) = db(state) {
        let current: Option<String> = store::get(&db, id).ok().and_then(|m| m["notice"].as_str().map(str::to_string));
        let text = match current {
            Some(current) if current.contains(notice) => current,
            Some(current) => format!("{current}\n{notice}"),
            None => notice.to_string(),
        };
        let _ = store::set_notice(&db, id, Some(&text));
    }
    changed(state, id);
}

/// Les noms des voix connues, pour que la dictée et les réunions sachent les écrire.
pub fn voice_names(state: &AppState) -> AppResult<Vec<String>> {
    Ok(store::voices(&*db(state)?)?.into_iter().map(|voice| voice.name).collect())
}

/// Le transcripteur local des réunions : le processus de dictée avec le modèle choisi dans Modèles d’IA.
fn local_transcriber(state: &AppState, settings: &Settings) -> AppResult<Arc<dyn Transcriber>> {
    let (_, path) = transcription_model(state)?;
    crate::voice::files::own_transcriber(state, path, &settings.language)
}

/// Le son d’un morceau : sa piste pour un enregistrement, le son entier pour un import.
fn read_track(folder: &Path, track: Option<usize>, start: u64, end: u64) -> Result<Vec<f32>, String> {
    match track {
        Some(track) => audio_file::read_channel(&folder.join("tracks.wav"), track, start, end),
        None => audio_file::read_range(&folder.join("audio.wav"), start, end),
    }
}

/// La langue réglée des réunions.
fn language_of(state: &AppState) -> String {
    settings(state).map(|settings| settings.language).unwrap_or_else(|_| "fr".into())
}

/// Transcrit les morceaux au fur et à mesure qu’ils arrivent, dans l’ordre. Rend quand le canal se ferme.
async fn transcribe_chunks(state: Arc<AppState>, id: String, transcriber: AppResult<Arc<dyn Transcriber>>, mut chunks: mpsc::UnboundedReceiver<Item>) {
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
                    crate::pill::live::heard(&id, start_ms, end_ms, chunk.track.unwrap_or(0), &text);
                }
            }
            Err(error) => {
                failures += 1;
                log::warn!("Réunion {id} : morceau non transcrit ({error})");
                if failures == 1 {
                    add_notice(&state, &id, &crate::i18n::fr(format!("Des passages n’ont pas pu être transcrits : {error}.")));
                }
            }
        }
    }
}

/// La réponse dite par Alfred en réunion (AP-13) : un passage à son nom, poussé à la page avec ses locuteurs.
fn said_by_alfred(state: &AppState, id: &str, start_ms: u64, end_ms: u64, text: &str) {
    let added = db(state).and_then(|db| store::add_alfred_segment(&db, id, start_ms, end_ms, text));
    match added {
        Ok(idx) => {
            live::emit(state, SEGMENT, json!({ "id": id, "segment": { "idx": idx, "startMs": start_ms, "endMs": end_ms, "text": text, "speaker": alfred::ALFRED_SPEAKER } }));
            live::emit(state, CHANGED, json!({ "id": id, "speakers": true }));
        }
        Err(error) => log::warn!("Réunion {id} : réponse d’Alfred non écrite ({})", error.message),
    }
}

/// Après l’enregistrement ou l’import : séparation des voix, puis réunion prête. `live` : la séparation faite pendant
/// l’enregistrement, que la dernière passe complète.
async fn finish(state: Arc<AppState>, id: String, live: Option<LiveVoices>) {
    live::forget_level(&id);
    let language = settings(&state).map(|s| s.language).unwrap_or_else(|_| "fr".into());
    let live = match live {
        Some(task) => task.await.ok().flatten(),
        None => None,
    };
    set_status(&state, &id, "diarizing", None);
    if let Err(error) = run_diarization(&state, &id, &language, live).await {
        add_notice(&state, &id, &crate::i18n::fr(format!("Voix non séparées : {}", error.message)));
    }
    if let Err(error) = db(&state).and_then(|db| identity::drop_prints(&db, &id)) {
        log::warn!("Réunion {id} : empreintes non effacées ({})", error.message);
    }
    activity().busy.remove(&id);
    set_status(&state, &id, "ready", None);
}

async fn run_diarization(state: &Arc<AppState>, id: &str, language: &str, live: Option<diarize::Live>) -> AppResult<()> {
    let wav = audio_path(state, id);
    if audio_file::samples(&wav) < SAMPLE_RATE * 2 {
        diarize::release();
        return Ok(());
    }
    let notifier = state.clone();
    let key = id.to_string();
    let progress = move |done: f32| {
        activity().busy.insert(key.clone(), done);
        live::emit(&notifier, CHANGED, json!({ "id": key, "progress": done }));
    };
    let started = Instant::now();
    let participants = {
        let state = state.clone();
        let key = id.to_string();
        blocking(&state, move |state| store::participants(&*db(state)?, &key)).await.unwrap_or(None)
    };
    // Séparée pendant l’enregistrement : il ne reste que les dernières fenêtres à calculer, puis tout est regroupé à
    // neuf. Les noms donnés suivent leur voix (`Names::Inherit`).
    let result = match live {
        Some(mut live) => {
            progress(0.5);
            live.set_participants(participants);
            tokio::task::spawn_blocking(move || live.finish()).await.map_err(|_| AppError::new("Séparation des voix interrompue.")).and_then(|result| result)
        }
        None => providers::diarizer(state, language).await?.diarize(&wav, participants, &progress).await,
    };
    diarize::release();
    let diarization = result?;
    log::info!("Réunion {id} : voix séparées en {:.1} s ({} locuteurs)", started.elapsed().as_secs_f64(), diarization.embeddings.len().max(diarization.turns.iter().map(|t| t.speaker + 1).max().unwrap_or(0)));
    let transcriber = async {
        let settings = settings(state)?;
        providers::transcriber(state, language, || local_transcriber(state, &settings)).await.map(|(transcriber, _)| transcriber)
    };
    split_and_apply(state, id, diarization, transcriber, Names::Inherit).await?;
    settle_people(state, id).await
}

/// Ne garde que les personnes (voir [`people`]) : l’empreinte de chaque passage d’une voix sans nom est prise pour le
/// rendre à qui l’a dit.
pub(crate) async fn settle_people(state: &Arc<AppState>, id: &str) -> AppResult<()> {
    let state = state.clone();
    let id = id.to_string();
    let done = tokio::task::spawn_blocking(move || {
        let wav = audio_path(&state, &id);
        let print = |track: Option<usize>, start: u64, end: u64| {
            diarize::print(&state, &wav, track, &[[start * SAMPLE_RATE / 1000, end * SAMPLE_RATE / 1000]]).unwrap_or_default()
        };
        keep_people(&state, &id, Some(&print))
    })
    .await
    .map_err(|_| AppError::new("Séparation des voix interrompue."))?;
    diarize::release();
    done
}

/// Sous cette durée, un passage n’a pas d’empreinte sûre.
const PRINT_MS: u64 = 1_000;

/// L’empreinte de la voix d’un passage : sa piste, son début et sa fin (ms).
type PrintOf<'a> = &'a dyn Fn(Option<usize>, u64, u64) -> Vec<f32>;

/// `print` : absent pendant l’enregistrement, où seules les voix sans parole sont écartées.
pub(crate) fn keep_people(state: &AppState, id: &str, print: Option<PrintOf<'_>>) -> AppResult<()> {
    let (mut rows, voices, segments, spans) = {
        let db = db(state)?;
        let saved = store::voices(&db)?;
        let (mut rows, mut voices) = (Vec::new(), Vec::new());
        for speaker in store::speakers(&db, id)? {
            let Some(number) = speaker["speaker"].as_i64().filter(|number| *number >= 0) else { continue };
            let named = speaker["named"] == true;
            let voice = speaker["voice"].as_str().map(str::to_string);
            let embedding = store::speaker_embedding(&db, id, number)?.unwrap_or_default();
            let kept = voice.as_ref().and_then(|voice| saved.iter().find(|known| known.id == *voice)).map(|known| known.embedding.clone());
            voices.push(people::Voice { speaker: number, named, prints: std::iter::once(embedding.clone()).chain(kept).filter(|print| !print.is_empty()).collect() });
            rows.push(store::Speaker {
                speaker: number,
                name: named.then(|| speaker["name"].as_str().unwrap_or_default().to_string()),
                voice,
                embedding,
                speech_ms: speaker["speechMs"].as_u64().unwrap_or(0),
            });
        }
        (rows, voices, store::segments(&db, id)?, store::segment_spans(&db, id)?)
    };
    // Sans passage transcrit, rien ne dit qui parle : les voix restent.
    if voices.is_empty() || segments.is_empty() {
        return Ok(());
    }
    let someone = voices.iter().any(|voice| voice.named);
    let passages: Vec<people::Passage> = segments
        .iter()
        .filter_map(|segment| {
            let idx = segment["idx"].as_i64()?;
            let speaker = segment["speaker"].as_i64();
            if speaker.is_some_and(|speaker| speaker < 0) {
                return None;
            }
            let span = spans.iter().find(|span| span.idx == idx)?;
            let unnamed = voices.iter().any(|voice| Some(voice.speaker) == speaker && !voice.named);
            // Le calcul se fait hors du verrou de la base.
            let print = print
                .filter(|_| someone && unnamed && span.end.saturating_sub(span.start) >= PRINT_MS)
                .map_or_else(Vec::new, |print| print(span.track, span.start, span.end));
            Some(people::Passage { idx, speaker, words: segment["text"].as_str().unwrap_or_default().split_whitespace().count(), print })
        })
        .collect();
    let settled = people::settle(&voices, &passages);
    if settled == people::Settled::default() {
        return Ok(());
    }
    let mut assignments: Vec<(i64, Option<i64>)> = passages.iter().map(|passage| (passage.idx, passage.speaker)).collect();
    for (idx, to) in &settled.moved {
        let Some((_, from)) = assignments.iter_mut().find(|(known, _)| known == idx) else { continue };
        let length = spans.iter().find(|span| span.idx == *idx).map_or(0, |span| span.end.saturating_sub(span.start));
        let from = std::mem::replace(from, *to);
        for row in &mut rows {
            if Some(row.speaker) == *to {
                row.speech_ms += length;
            }
            if Some(row.speaker) == from {
                row.speech_ms = row.speech_ms.saturating_sub(length);
            }
        }
    }
    rows.retain(|row| !settled.dropped.contains(&row.speaker));
    if print.is_some() {
        diarize::journal(&dir(state, id), &format!("Personnes : {} passages rattachés, {} voix sans parole écartées", settled.moved.len(), settled.dropped.len()));
    }
    store::replace_speakers(&mut *db(state)?, id, &rows, &assignments, false)?;
    Ok(())
}

/// Coupe les passages où un autre locuteur parle (voir [`split_at_speaker_changes`]), puis attribue les locuteurs.
/// Le transcripteur n’est créé que si un passage est à couper.
async fn split_and_apply(
    state: &Arc<AppState>,
    id: &str,
    diarization: Diarization,
    transcriber: impl std::future::Future<Output = AppResult<Arc<dyn Transcriber>>>,
    names: Names,
) -> AppResult<()> {
    let plan = split_plan(&*db(state)?, id, &diarization)?;
    if !plan.is_empty() {
        match transcriber.await {
            Ok(transcriber) => split_at_speaker_changes(state, id, plan, transcriber.as_ref()).await,
            Err(error) => log::warn!("Réunion {id} : passages non redécoupés, transcription indisponible ({})", error.message),
        }
    }
    let state = state.clone();
    let id = id.to_string();
    tokio::task::spawn_blocking(move || apply_diarization(&state, &id, &diarization, names, true)).await.map_err(|_| AppError::new("Séparation des voix interrompue."))?
}

/// Les passages à couper : `(numéro, piste, morceaux (début, fin) en ms)`.
type SplitPlan = Vec<(i64, Option<usize>, Vec<(u64, u64)>)>;

/// Les pistes d’un passage : le son entier, le micro, le son du système.
const TRACKS: [Option<usize>; 3] = [None, Some(diarize::MIC), Some(diarize::SYSTEM)];

/// Les passages à couper, du dernier au premier (une coupe renumérote ceux qui suivent).
fn split_plan(db: &rusqlite::Connection, id: &str, diarization: &Diarization) -> AppResult<SplitPlan> {
    let turns = TRACKS.map(|track| diarization.turns_on(track));
    let mut plan: SplitPlan = store::segment_spans(db, id)?
        .into_iter()
        .filter_map(|store::Span { idx, start, end, track }| {
            let pieces = diarize::cluster::pieces(&turns[track.map_or(0, |t| t + 1)], start as f64 / 1000.0, end as f64 / 1000.0, diarize::cluster::MIN_SPLIT_SPEECH);
            let ms: Vec<(u64, u64)> = pieces.iter().map(|(a, b, _)| ((a * 1000.0).round() as u64, (b * 1000.0).round() as u64)).collect();
            (ms.len() > 1).then(|| {
                // Les bornes extrêmes restent celles du passage, au milliseconde près.
                let mut ms = ms;
                ms[0].0 = start;
                ms.last_mut().expect("deux morceaux").1 = end;
                (idx, track, ms)
            })
        })
        .collect();
    plan.sort_by_key(|(idx, ..)| std::cmp::Reverse(*idx));
    Ok(plan)
}

/// Le dernier tour du modèle peut s’arrêter un peu avant la fin du dernier mot d’un passage qu’il a pourtant entendu.
const HEARD_SLACK: f64 = 0.5;

/// La séparation a entendu tous les mots d’un passage : `heard`, la fin de son dernier tour (secondes).
fn heard_all(words: &[Word], heard: f64) -> bool {
    words.last().is_some_and(|word| word.1 as f64 / 1000.0 <= heard + HEARD_SLACK)
}

/// Coupe aux mots les passages dits par plusieurs voix, du dernier au premier (une coupe renumérote ceux qui suivent).
/// Un passage pas entendu jusqu’au bout attend : une coupe ne se défait pas. Rend le nombre de passages coupés.
/// En direct, c’est la seule coupe ; à la fin, les morceaux retranscrits ne laissent que les répliques courtes.
fn cut_at_words(db: &mut rusqlite::Connection, id: &str, turns: &[Vec<providers::Turn>; 3], heard: f64, finished: bool) -> AppResult<usize> {
    let timed = store::segment_words(db, id)?;
    let mut cut = 0;
    for store::Span { idx, start, end, track } in store::segment_spans(db, id)?.into_iter().rev() {
        let Some(words) = timed.get(&idx).filter(|words| heard_all(words, heard)) else { continue };
        let parts = words::pieces(&turns[track.map_or(0, |t| t + 1)], words, start, end, finished);
        if !parts.is_empty() {
            store::split_segment(db, id, idx, &parts)?;
            cut += 1;
        }
    }
    Ok(cut)
}

/// Un passage transcrit d’un bloc (4 à 25 s, coupé sur les silences) peut contenir plusieurs voix : il prendrait
/// celle qui parle le plus et effacerait les autres. Chaque morceau d’un passage à couper est retranscrit depuis le
/// son, et le passage est remplacé par ses morceaux. Si un morceau ne se transcrit pas, le passage reste entier :
/// aucun texte n’est perdu. Un morceau qui ne rend aucun texte garde les mots que le passage avait à ce moment-là ;
/// sans eux, il rejoint le morceau voisin.
async fn split_at_speaker_changes(state: &Arc<AppState>, id: &str, plan: SplitPlan, transcriber: &dyn Transcriber) {
    let folder = dir(state, id);
    let language = language_of(state);
    let mut split = 0;
    'passages: for (idx, track, pieces) in plan {
        let original = db(state).and_then(|db| store::segment_words(&db, id)).ok().and_then(|mut words| words.remove(&idx)).unwrap_or_default();
        let mut parts: Vec<(u64, u64, String)> = Vec::with_capacity(pieces.len());
        let mut timed: Vec<Vec<Word>> = Vec::with_capacity(pieces.len());
        for (start, end) in pieces {
            let path = folder.clone();
            let samples = match tokio::task::spawn_blocking(move || read_track(&path, track, start * SAMPLE_RATE / 1000, end * SAMPLE_RATE / 1000)).await {
                Ok(Ok(samples)) => samples,
                _ => continue 'passages,
            };
            match transcriber.transcribe_timed(samples).await {
                Ok(heard) => {
                    let mut text = heard.text.trim().to_string();
                    let silent = text.is_empty() || chunker::is_hallucination(&text) || chunker::is_noise(&text, &language, heard.sure);
                    let said = if silent {
                        let within = |word: &&Word| (start..end).contains(&((word.0 + word.1) / 2));
                        let said: Vec<Word> = original.iter().filter(within).cloned().collect();
                        text = said.iter().map(|word| word.2.as_str()).collect::<Vec<_>>().join(" ");
                        said
                    } else {
                        words::placed(&text, heard.words, start)
                    };
                    match parts.last_mut() {
                        // Ni texte ni mot : le temps du morceau revient au précédent (ou au suivant, pour le premier).
                        Some(last) if text.is_empty() => last.1 = end,
                        Some(last) if last.2.is_empty() => {
                            *last = (last.0, end, text);
                            *timed.last_mut().expect("un morceau") = said;
                        }
                        _ => {
                            parts.push((start, end, text));
                            timed.push(said);
                        }
                    }
                }
                Err(error) => {
                    log::warn!("Réunion {id} : passage {idx} gardé entier, morceau non transcrit ({error})");
                    continue 'passages;
                }
            }
        }
        if parts.len() < 2 || parts.iter().any(|part| part.2.is_empty()) {
            continue;
        }
        let written = db(state).and_then(|mut db| {
            store::split_segment(&mut db, id, idx, &parts)?;
            timed.iter().enumerate().try_for_each(|(i, words)| store::set_segment_words(&db, id, idx + i as i64, words))
        });
        match written {
            Ok(()) => split += 1,
            Err(error) => log::warn!("Réunion {id} : passage {idx} non redécoupé ({})", error.message),
        }
    }
    if split > 0 {
        log::info!("Réunion {id} : {split} passages redécoupés aux changements de locuteur");
    }
}

/// Ce que deviennent les noms déjà donnés aux locuteurs d’une réunion quand une séparation est appliquée.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Names {
    /// Aucun : seules les voix enregistrées sont reconnues (essais).
    #[cfg(test)]
    Fresh,
    /// Les numéros viennent de la séparation en direct, stables : un locuteur nommé garde son nom par son numéro.
    KeepNumbers,
    /// Une séparation complète renumérote : chaque nom va au locuteur dont l’empreinte est la plus proche (voir
    /// [`inherit_names`]).
    Inherit,
}

/// Attribue un locuteur à chaque passage et reconnaît les voix enregistrées (voir [`Names`] pour les noms déjà
/// donnés). Un locuteur sans temps de parole et sans nom n’a pas de ligne : pas de voix fantôme à nommer.
/// `finished` : la séparation est complète (la réunion est marquée « voix séparées »).
pub fn apply_diarization(state: &AppState, id: &str, diarization: &Diarization, names: Names, finished: bool) -> AppResult<()> {
    // Le verrou de la base est tenu de la lecture des noms à l’écriture : un nom donné pendant ce temps n’est pas perdu.
    let mut db = db(state)?;
    // Un passage du micro ne va qu’à une voix du micro, un passage de la visio qu’à une voix de la visio.
    let turns = TRACKS.map(|track| diarization.turns_on(track));
    // En direct, la séparation est en retard sur le texte. Une phrase dite après son dernier tour attend la passe
    // suivante : donnée à la voix la plus proche, elle prêterait ses mots, puis son nom, à quelqu’un d’autre.
    let heard = if finished { f64::INFINITY } else { diarization.turns.iter().map(|turn| turn.end).fold(0.0, f64::max) };
    // La coupe aux mots ne coûte rien : elle suit chaque passe, sous le même verrou que l’attribution.
    let cut = cut_at_words(&mut db, id, &turns, heard, finished)?;
    if cut > 0 {
        log::info!("Réunion {id} : {cut} passages coupés aux mots");
    }
    let spans = store::segment_spans(&db, id)?;
    let timed = store::segment_words(&db, id)?;
    let assignments: Vec<(i64, Option<i64>)> = spans
        .iter()
        .map(|span| {
            let turns = &turns[span.track.map_or(0, |t| t + 1)];
            let (start, end) = (span.start as f64 / 1000.0, span.end as f64 / 1000.0);
            // Sans temps de mots, un passage commencé avant le dernier tour est nommé, comme avant.
            let speaker = match timed.get(&span.idx) {
                Some(words) if heard_all(words, heard) => words::speaker(turns, words).or_else(|| diarization.speaker_of(turns, span.track, start, end)),
                None if start < heard => diarization.speaker_of(turns, span.track, start, end),
                _ => None,
            };
            (span.idx, speaker.map(|s| s as i64))
        })
        .collect();
    let count = diarization.turns.iter().map(|t| t.speaker + 1).max().unwrap_or(0).max(diarization.embeddings.len());
    let mut speech = vec![0u64; count];
    for turn in &diarization.turns {
        speech[turn.speaker] += ((turn.end - turn.start) * 1000.0) as u64;
    }
    let embedding = |s: usize| diarization.embeddings.get(s).cloned().unwrap_or_default();
    let same = |a: usize, b: usize| {
        let (a, b) = (embedding(a), embedding(b));
        !a.is_empty() && !b.is_empty() && diarize::cluster::cosine(&a, &b) >= diarize::cluster::SAME_SPEAKER_AGAIN
    };
    // Les noms repris : par numéro (direct) ou par voix (séparation complète).
    let mut kept: Vec<Option<store::SpeakerName>> = match names {
        #[cfg(test)]
        Names::Fresh => vec![None; count],
        Names::KeepNumbers => {
            let named: std::collections::HashMap<i64, store::SpeakerName> = store::speaker_names(&db, id)?.into_iter().collect();
            (0..count).map(|s| named.get(&(s as i64)).cloned()).collect()
        }
        Names::Inherit => {
            let printed: Vec<store::NamedSpeaker> = store::named_speakers(&db, id)?.into_iter().filter(|(.., print)| !print.is_empty()).collect();
            let inherited = inherit_names(&printed, &diarization.embeddings, count);
            if finished {
                let lines: Vec<String> = inherited.iter().enumerate().filter_map(|(s, heir)| heir.as_ref().map(|h| h.describe(s))).collect();
                diarize::journal(&dir(state, id), &format!("Noms repris : {}", if lines.is_empty() { "aucun".to_string() } else { lines.join(" ; ") }));
            }
            // Une réunion déjà traitée n’a plus d’empreintes : ses noms suivent les moments où chacun parle.
            let by_time = identity::heirs_by_time(&identity::spoken(&db, id)?, &identity::without_print(&db, id)?, &turns, count, &same);
            inherited.into_iter().zip(by_time).map(|(heir, by_time)| heir.and_then(|h| h.name).or(by_time)).collect()
        }
    };
    // Ce que l’utilisateur a dit l’emporte sur ce que la séparation reprend.
    let said = identity::Said::read(&identity::marks(&db, id)?, diarization, &spans);
    identity::settle(&mut kept, &said, &same);
    // Les voix déjà portées par un locuteur nommé ne sont pas reconnues une seconde fois, ni une voix du même nom ; les
    // autres locuteurs sont comparés aux voix enregistrées.
    let taken = |voice: &store::Voice| {
        kept.iter().flatten().any(|(name, known)| known.as_ref() == Some(&voice.id) || name.to_lowercase() == voice.name.to_lowercase())
    };
    // Personnes présentes données : seules leurs voix sont candidates, avec un seuil plus bas. Une voix absente n’est
    // jamais proposée.
    let people = store::people(&db, id)?;
    let threshold = if people.is_empty() { VOICE_MATCH } else { EXPECTED_VOICE_MATCH };
    let voices: Vec<store::Voice> =
        store::voices(&db)?.into_iter().filter(|voice| !taken(voice) && (people.is_empty() || people.contains(&voice.id))).collect();
    let open: Vec<Vec<f32>> = (0..count).map(|s| if kept[s].is_some() { Vec::new() } else { embedding(s) }).collect();
    let recognized = recognize(&voices, &open, threshold, &said.refused);
    let how: Vec<&str> = (0..count)
        .map(|s| match (&kept[s], &recognized[s]) {
            _ if said.names.contains_key(&s) => "nom donné",
            (Some(_), _) => "nom repris",
            (None, Some(_)) => "voix reconnue",
            (None, None) => "sans nom",
        })
        .collect();
    let named: Vec<Option<store::SpeakerName>> = kept.into_iter().zip(recognized).map(|(kept, found)| kept.or(found.map(|(voice, name)| (name, Some(voice))))).collect();
    // Un nom, une personne : les voix du même nom se rejoignent.
    let person = identity::fold(&named, &said.groups);
    let together = |s: usize| (0..count).filter(|&other| person[other] == s).collect::<Vec<_>>();
    let mut report = Vec::new();
    let mut speakers: Vec<store::Speaker> = Vec::new();
    for s in (0..count).filter(|&s| person[s] == s) {
        let voices = together(s);
        let speech_ms: u64 = voices.iter().map(|&s| speech[s]).sum();
        // Le nom dit par l’utilisateur l’emporte, tel qu’il l’a écrit.
        let told = voices.iter().find_map(|s| said.names.get(s).map(|((name, _), _)| name.clone()));
        let name = told.or_else(|| voices.iter().find_map(|&s| named[s].as_ref().map(|(name, _)| name.clone())));
        if speech_ms == 0 && name.is_none() {
            continue;
        }
        let voice = voices.iter().find_map(|&s| named[s].as_ref().and_then(|(_, voice)| voice.clone()));
        // L’empreinte de la voix qui a le plus parlé est la plus sûre.
        let print = voices.iter().copied().filter(|&s| !embedding(s).is_empty()).max_by_key(|&s| (speech[s], std::cmp::Reverse(s))).map(embedding).unwrap_or_default();
        let also: Vec<String> = voices.iter().filter(|&&other| other != s).map(|other| (other + 1).to_string()).collect();
        report.push(format!(
            "locuteur {}{} : {:.1} s, {}{}",
            s + 1,
            if also.is_empty() { String::new() } else { format!(" (et {})", also.join(", ")) },
            speech_ms as f64 / 1000.0,
            how[s],
            name.as_ref().map(|n| format!(" « {n} »")).unwrap_or_default()
        ));
        speakers.push(store::Speaker { speaker: s as i64, name, voice, embedding: print, speech_ms });
    }
    let mut assignments: Vec<(i64, Option<i64>)> = assignments.into_iter().map(|(idx, speaker)| (idx, speaker.map(|s| person[s as usize] as i64))).collect();
    // Les passages corrigés un par un, chez leur personne, créée si elle n’a pas d’autre voix ici.
    for (idx, (name, voice)) in &said.passages {
        let to = match speakers.iter().find(|speaker| speaker.name.as_ref().is_some_and(|known| known.to_lowercase() == name.to_lowercase())) {
            Some(speaker) => speaker.speaker,
            None => {
                let speaker = speakers.iter().map(|speaker| speaker.speaker + 1).max().unwrap_or(0).max(identity::ADDED);
                speakers.push(store::Speaker { speaker, name: Some(name.clone()), voice: voice.clone(), embedding: Vec::new(), speech_ms: 0 });
                speaker
            }
        };
        let length = spans.iter().find(|span| span.idx == *idx).map_or(0, |span| span.end.saturating_sub(span.start));
        let Some((_, from)) = assignments.iter_mut().find(|(known, _)| known == idx) else { continue };
        let from = std::mem::replace(from, Some(to));
        for speaker in &mut speakers {
            if speaker.speaker == to {
                speaker.speech_ms += length;
            }
            if Some(speaker.speaker) == from {
                speaker.speech_ms = speaker.speech_ms.saturating_sub(length);
            }
        }
    }
    store::replace_speakers(&mut db, id, &speakers, &assignments, finished)?;
    // Une voix que l’utilisateur a accepté de garder avant qu’elle soit séparée.
    for (s, ((name, _), mark)) in &said.names {
        let Some(mark) = mark else { continue };
        let speaker = person[*s] as i64;
        let Some(print) = speakers.iter().find(|known| known.speaker == speaker).map(|known| known.embedding.clone()).filter(|print| !print.is_empty()) else { continue };
        let voice = remember_voice(state, &db, id, speaker, name, print)?;
        store::set_speaker(&db, id, speaker, Some(name), Some(&voice))?;
        identity::kept_voice(&db, *mark, &voice)?;
    }
    if finished {
        diarize::journal(&dir(state, id), &format!("Locuteurs enregistrés ({} sur {count}) : {}", speakers.len(), report.join(" ; ")));
        refresh_named_voices(state, &db, id, &speakers)?;
    }
    Ok(())
}

/// À la fin de la séparation d’une réunion : une voix nommée en dernier dans cette réunion prend l’empreinte finale de
/// son locuteur (sur tout le son, plus sûre que celle du direct, prise après quelques secondes). Une voix nommée depuis
/// dans une autre réunion n’est pas touchée : relancer une vieille réunion n’écrase pas un nommage plus récent.
fn refresh_named_voices(state: &AppState, db: &rusqlite::Connection, id: &str, speakers: &[store::Speaker]) -> AppResult<()> {
    for mut voice in store::voices(db)?.into_iter().filter(|voice| voice.source_meeting.as_deref() == Some(id)) {
        // Le locuteur qui porte la voix et a le plus parlé (une même voix peut être scindée en deux locuteurs).
        let Some(speaker) = speakers
            .iter()
            .filter(|s| s.voice.as_deref() == Some(voice.id.as_str()) && !s.embedding.is_empty())
            .max_by_key(|s| s.speech_ms)
        else {
            diarize::journal(&dir(state, id), &format!("Empreinte de « {} » gardée : aucun locuteur ne porte plus ce nom.", voice.name));
            continue;
        };
        let mut embedding = speaker.embedding.clone();
        diarize::cluster::normalize(&mut embedding);
        diarize::journal(&dir(state, id), &replaced_line(&voice, &embedding, &format!("empreinte finale du locuteur {}", speaker.speaker + 1)));
        voice.embedding = embedding;
        voice.source_speaker = Some(speaker.speaker);
        store::save_voice(db, &voice)?;
        keep_voice_clip(state, db, &voice.id, id, speaker.speaker, false)?;
    }
    Ok(())
}

/// La ligne du journal d’un remplacement d’empreinte : la voix, l’ancienne source et la similarité entre l’ancienne
/// empreinte et la nouvelle.
fn replaced_line(voice: &store::Voice, embedding: &[f32], why: &str) -> String {
    let source = match (&voice.source_meeting, voice.source_speaker) {
        (Some(meeting), Some(speaker)) => format!("réunion {meeting}, locuteur {}", speaker + 1),
        (Some(meeting), None) => format!("réunion {meeting}"),
        _ => "inconnue (moyenne d’avant)".to_string(),
    };
    format!(
        "Empreinte de « {} » remplacée ({why}) ; ancienne source : {source} ; similarité ancienne / nouvelle : {:.2}",
        voice.name,
        diarize::cluster::cosine(&voice.embedding, embedding)
    )
}

/// Le nom proposé à un locuteur d’une nouvelle séparation, et la décision, pour le journal.
#[derive(Clone, Debug, PartialEq)]
pub struct Heir {
    /// `(nom, voix enregistrée)` repris, ou rien.
    pub name: Option<(String, Option<String>)>,
    /// Le locuteur nommé le plus proche et la similarité.
    pub nearest: String,
    pub similarity: f32,
    pub how: &'static str,
}

impl Heir {
    fn describe(&self, speaker: usize) -> String {
        format!("locuteur {} : {} « {} » ({:.2})", speaker + 1, self.how, self.nearest, self.similarity)
    }
}

/// Les noms repris par les locuteurs d’une nouvelle séparation, un pour un : les paires locuteur / locuteur nommé
/// les plus proches d’abord, au moins [`diarize::cluster::SAME_SPEAKER`]. Un second locuteur ne reprend un nom déjà
/// donné qu’à partir de [`diarize::cluster::SAME_SPEAKER_AGAIN`] (la même voix scindée) : une autre personne, même
/// proche, ne prend pas le nom de la première. Rend, par locuteur, la décision (le plus proche, même refusé).
pub fn inherit_names(named: &[store::NamedSpeaker], embeddings: &[Vec<f32>], count: usize) -> Vec<Option<Heir>> {
    use diarize::cluster::{cosine, SAME_SPEAKER, SAME_SPEAKER_AGAIN};
    let similarity = |s: usize, n: usize| embeddings.get(s).filter(|e| !e.is_empty()).map(|e| cosine(e, &named[n].2));
    let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
    for s in 0..count {
        for n in 0..named.len() {
            if let Some(value) = similarity(s, n).filter(|v| *v >= SAME_SPEAKER) {
                pairs.push((value, s, n));
            }
        }
    }
    pairs.sort_by(|a, b| b.0.total_cmp(&a.0));
    let heir = |n: usize, value: f32, given: bool, how: &'static str| Heir {
        name: given.then(|| (named[n].0.clone(), named[n].1.clone())),
        nearest: named[n].0.clone(),
        similarity: value,
        how,
    };
    let mut out: Vec<Option<Heir>> = vec![None; count];
    let mut given = vec![false; named.len()];
    for (value, s, n) in pairs {
        if out[s].is_none() && !given[n] {
            given[n] = true;
            out[s] = Some(heir(n, value, true, "nom repris"));
        }
    }
    for (s, slot) in out.iter_mut().enumerate() {
        if slot.is_some() {
            continue;
        }
        let nearest = (0..named.len()).filter_map(|n| similarity(s, n).map(|v| (n, v))).max_by(|a, b| a.1.total_cmp(&b.1));
        *slot = nearest.map(|(n, value)| {
            if value >= SAME_SPEAKER_AGAIN {
                heir(n, value, true, "nom repris une seconde fois (même voix)")
            } else if value >= SAME_SPEAKER {
                heir(n, value, false, "nom déjà donné, non repris ; plus proche")
            } else {
                heir(n, value, false, "aucun nom ; plus proche")
            }
        });
    }
    out
}

/// Les voix enregistrées reconnues parmi les locuteurs : chaque voix va au plus à un locuteur, le plus proche
/// d’abord, au-dessus de `threshold` ([`VOICE_MATCH`], ou [`EXPECTED_VOICE_MATCH`] parmi les personnes présentes).
/// `refused` : les voix que l’utilisateur a refusées à un locuteur. Rend `(voix, nom)` par locuteur.
pub fn recognize(voices: &[store::Voice], embeddings: &[Vec<f32>], threshold: f32, refused: &[(usize, String)]) -> Vec<Option<(String, String)>> {
    let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
    for (s, embedding) in embeddings.iter().enumerate() {
        for (v, voice) in voices.iter().enumerate() {
            let similarity = diarize::cluster::cosine(embedding, &voice.embedding);
            if similarity >= threshold && !refused.iter().any(|(speaker, refused)| *speaker == s && *refused == voice.id) {
                pairs.push((similarity, s, v));
            }
        }
    }
    pairs.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out = vec![None; embeddings.len()];
    let mut used = vec![false; voices.len()];
    for (_, s, v) in pairs {
        if out[s].is_none() && !used[v] {
            used[v] = true;
            out[s] = Some((voices[v].id.clone(), voices[v].name.clone()));
        }
    }
    out
}

/// La séparation des voix pendant l’enregistrement, rendue à l’arrêt pour que la séparation finale la complète.
type LiveVoices = tokio::task::JoinHandle<Option<diarize::Live>>;

/// Intervalle entre deux passes de la séparation en direct : une voix nouvelle est signalée 27 à 42 s après avoir
/// commencé à parler (Nemotron rend les tours par blocs de 27 s).
const LIVE_EVERY: Duration = Duration::from_secs(15);

/// La séparation des voix suit-elle l’enregistrement ? Sur ce poste seulement, modèle installé : un service distant
/// ne rend pas d’empreinte pour relier ses passes.
async fn local_diarization(state: &Arc<AppState>) -> bool {
    matches!(crate::ai_providers::resolve(state, crate::ai_providers::Capability::Diarization).await, Ok(crate::ai_providers::Provider::Local))
        && diarize::installed(state)
}

/// Sépare les voix au fil de l’enregistrement : à chaque passe, chaque passage reçoit son locuteur et la page relit
/// la réunion (`changed` avec `speakers`) ; un locuteur sans nom est une voix à nommer. Rend la séparation à l’arrêt ;
/// `None` après une panne, et la séparation finale reprend alors tout le son.
async fn diarize_live(state: Arc<AppState>, id: String, stop: Arc<AtomicBool>) -> Option<diarize::Live> {
    let mut live = diarize::Live::new(state.clone(), audio_path(&state, &id));
    loop {
        let wake = Instant::now() + LIVE_EVERY;
        while Instant::now() < wake {
            if stop.load(Ordering::SeqCst) {
                return Some(live);
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        // Le nombre de participants peut être donné pendant l’enregistrement.
        let (state2, id2) = (state.clone(), id.clone());
        let participants = blocking(&state2, move |state| store::participants(&*db(state)?, &id2)).await.unwrap_or(None);
        live.set_participants(participants);
        let (back, result) = tokio::task::spawn_blocking(move || {
            let result = live.advance();
            (live, result)
        })
        .await
        .ok()?;
        live = back;
        match result {
            Ok(Some(diarization)) => {
                let (state2, id2) = (state.clone(), id.clone());
                let applied = tokio::task::spawn_blocking(move || {
                    apply_diarization(&state2, &id2, &diarization, Names::KeepNumbers, false)?;
                    keep_people(&state2, &id2, None)
                });
                match applied.await {
                    Ok(Ok(())) => {
                        live::emit(&state, CHANGED, json!({ "id": id, "speakers": true }));
                        crate::pill::voices::follow(&state, &id);
                    }
                    Ok(Err(error)) => log::warn!("Réunion {id} : voix en direct non enregistrées ({})", error.message),
                    Err(_) => return None,
                }
            }
            Ok(None) => {}
            Err(error) => {
                log::warn!("Réunion {id} : séparation des voix en direct arrêtée ({}), elle se fera à la fin", error.message);
                return None;
            }
        }
    }
}

fn new_id() -> String {
    let now = chrono::Local::now();
    format!("{}-{}", now.format("%Y%m%d-%H%M%S"), &uuid::Uuid::new_v4().simple().to_string()[..6])
}

fn default_title(prefix: &str) -> String {
    // Titre gardé tel quel : écrit dans la langue choisie au moment de l’enregistrement.
    crate::i18n::tr(&format!("{prefix} du {}", chrono::Local::now().format("%d/%m/%Y à %H:%M")))
}

/// Attente la plus longue du transcripteur : au-delà, la réunion le dit au lieu de rester « en transcription ».
const PREPARE_WAIT: Duration = Duration::from_secs(60);
/// Une panne connue tout de suite (modèle absent, pas de son du système) part avec la réponse du démarrage.
const KNOWN_WAIT: Duration = Duration::from_millis(1_500);

/// Sans aucun échantillon du micro depuis ce délai, il est perdu (casque débranché, micro par défaut changé).
const MIC_LOST: Duration = Duration::from_secs(3);
/// Un silence parfait aussi long vient d’un micro coupé ou refusé par le système, pas d’une pièce calme.
const MIC_SILENT: u64 = SAMPLE_RATE * 10;

/// L’enregistrement en cours est unique dans le processus : les essais qui en lancent ou en arrêtent un passent un par
/// un, sinon l’un arrête celui de l’autre.
#[cfg(test)]
pub(crate) static ONE_RECORDING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Une réunion qui commence.
struct NewRecording {
    kind: Kind,
    id: String,
    title: String,
    model: String,
    participants: Option<u32>,
    people: Vec<String>,
    /// Le titre est donné par qui lance l’enregistrement.
    titled: bool,
}

/// Ce qu’on enregistre : une réunion, ou la conversation continue avec Alfred (AP-146).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Meeting,
    /// Des morceaux courts (la phrase part à son silence, en ms) et un son qui s’efface.
    Conversation { silence_ms: u32 },
}

/// Le son d’une conversation finie reste ce temps ; son texte, toujours.
pub(crate) const SOUND_KEPT_DAYS: i64 = 7;

fn conversation_title() -> String {
    use chrono::Datelike;
    const MONTHS: [&str; 12] = [
        crate::i18n::fr("janvier"), crate::i18n::fr("février"), crate::i18n::fr("mars"), crate::i18n::fr("avril"), crate::i18n::fr("mai"), crate::i18n::fr("juin"),
        crate::i18n::fr("juillet"), crate::i18n::fr("août"), crate::i18n::fr("septembre"), crate::i18n::fr("octobre"), crate::i18n::fr("novembre"), crate::i18n::fr("décembre"),
    ];
    let now = chrono::Local::now();
    let (day, month, time) = (now.day(), crate::i18n::tr(MONTHS[now.month0() as usize]), now.format("%H:%M"));
    // Titre gardé tel quel, dans la langue du moment.
    crate::i18n::tr(&format!("Conversation du {day} {month}, {time}"))
}

/// Au-delà, le micro ne s’est pas ouvert. Le micro lui-même a 8 s ([`capture`]) ; le reste couvre l’attente d’un autre
/// démarrage et des réglages.
const OPENING_WAIT: Duration = Duration::from_millis(if cfg!(test) { 900 } else { 10_000 });

/// Écoutes dont le micro s’ouvre encore : « Arrêter » les abandonne.
#[track_caller]
fn openings() -> crate::held::Guard<'static, std::collections::HashMap<String, Arc<tokio::sync::Notify>>> {
    static OPENINGS: OnceLock<crate::held::Mutex<std::collections::HashMap<String, Arc<tokio::sync::Notify>>>> = OnceLock::new();
    OPENINGS.get_or_init(|| crate::held::Mutex::new("ouvertures", Default::default())).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// L’ouverture du micro d’une réunion : la pastille la montre dès la demande, elle a une fin, et « Arrêter » l’abandonne.
struct Opening<'a> {
    state: &'a Arc<AppState>,
    id: String,
    stopped: Arc<tokio::sync::Notify>,
}

impl<'a> Opening<'a> {
    fn new(state: &'a Arc<AppState>, title: &str) -> Self {
        let (id, stopped) = (new_id(), Arc::new(tokio::sync::Notify::new()));
        openings().insert(id.clone(), stopped.clone());
        crate::pill::activities::meeting_opening(state, &id, title);
        Self { state, id, stopped }
    }

    /// Mène `work` au plus tard à [`OPENING_WAIT`]. Abandonné, un micro qui répond ensuite se referme seul.
    async fn within<T>(&self, work: impl std::future::Future<Output = AppResult<T>>) -> AppResult<T> {
        tokio::select! {
            done = tokio::time::timeout(OPENING_WAIT, work) => done.unwrap_or_else(|_| {
                Err(AppError::new(format!("Enregistrement impossible : le micro ne répond pas. {}", capture::mic_help())))
            }),
            () = self.stopped.notified() => Err(AppError::new("L’écoute a été arrêtée avant que le micro s’ouvre.")),
        }
    }
}

impl Drop for Opening<'_> {
    fn drop(&mut self) {
        openings().remove(&self.id);
        // L’enregistrement a pris la suite : lui seul ferme l’activité.
        if activity().recording.as_ref().is_none_or(|(id, _)| *id != self.id) {
            crate::pill::activities::meeting_ended(self.state, &self.id);
        }
    }
}

/// Commence l’enregistrement d’une réunion. Rend la réunion créée ; le micro enregistre quand elle revient. Le reste
/// (son du système, transcripteur, séparation des voix) se prépare pendant que le son s’écrit.
///
/// `open` ouvre le micro, puis le son du système si demandé : [`capture::open`], ou un micro d’essai.
pub(crate) async fn start_recording(
    state: &Arc<AppState>,
    title: Option<String>,
    participants: Option<u32>,
    people: Vec<String>,
    open: impl FnOnce(bool) -> Result<capture::Opened, String> + Send + 'static,
) -> AppResult<Value> {
    start_recording_of(state, Kind::Meeting, title, participants, people, open).await
}

/// Comme [`start_recording`], pour ce genre d’enregistrement.
pub(crate) async fn start_recording_of(
    state: &Arc<AppState>,
    kind: Kind,
    title: Option<String>,
    participants: Option<u32>,
    people: Vec<String>,
    open: impl FnOnce(bool) -> Result<capture::Opened, String> + Send + 'static,
) -> AppResult<Value> {
    // Deux démarrages à la fois (la page et un agent) ouvriraient deux fois le micro.
    static STARTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let free = || match activity().recording.clone() {
        Some((id, _)) => Err(AppError::with_detail("Une réunion est déjà en cours d’enregistrement.", json!({ "id": id }))),
        None => Ok(()),
    };
    check_participants(participants)?;
    free()?;
    let titled = title.as_ref().is_some_and(|title| !title.trim().is_empty());
    let title = title.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| match kind {
        Kind::Meeting => default_title(&crate::i18n::tr("Réunion")),
        Kind::Conversation { .. } => conversation_title(),
    });
    let opening = Opening::new(state, title.trim());
    let prepared = async {
        let starting = STARTING.lock().await;
        free()?;
        let (people, settings, model) = blocking(state, move |state| {
            // La base se relâche avant `settings`, qui la reprend : dans une même expression, ce fil s’attendrait
            // lui-même et tout Alfred avec lui.
            let people = check_people(&*db(state)?, people)?;
            Ok((people, settings(state)?, transcription_model_id(state)))
        })
        .await?;
        let system = settings.system_audio;
        let opened = tokio::task::spawn_blocking(move || open(system))
            .await
            .map_err(|_| AppError::new("Le micro ne s’ouvre pas."))?
            .map_err(|error| AppError::new(format!("Enregistrement impossible : {error}. {}", capture::mic_help())))?;
        Ok((starting, people, settings, model, opened))
    };
    let (_starting, people, settings, model, opened) = opening.within(prepared).await?;
    let transcriber = {
        let (state, settings) = (state.clone(), settings.clone());
        async move { providers::transcriber(&state, &settings.language, || local_transcriber(&state, &settings)).await.map(|(transcriber, _)| transcriber) }
    };
    let voices = {
        let state = state.clone();
        async move { local_diarization(&state).await }
    };
    let new = NewRecording { kind, id: opening.id.clone(), title: title.trim().to_string(), model, participants, people, titled };
    record_opened(state, &settings.language, new, opened, transcriber, voices).await
}

/// L’enregistreur part tout de suite sur les flux ouverts. `transcriber` et `voices` (la séparation suit-elle
/// l’enregistrement ?) se préparent en arrière-plan : les morceaux attendent dans leur file, relus dans le WAV.
async fn record_opened(
    state: &Arc<AppState>,
    language: &str,
    new: NewRecording,
    opened: capture::Opened,
    transcriber: impl std::future::Future<Output = AppResult<Arc<dyn Transcriber>>> + Send + 'static,
    voices: impl std::future::Future<Output = bool> + Send + 'static,
) -> AppResult<Value> {
    let id = new.id.clone();
    tokio::fs::create_dir_all(dir(state, &id)).await.map_err(|error| AppError::new(format!("Dossier des réunions inaccessible : {error}")))?;
    {
        let db = db(state)?;
        store::create(&db, &store::NewMeeting { id: &id, title: &new.title, source: "record", status: "recording", language, model: &new.model })?;
        if matches!(new.kind, Kind::Conversation { .. }) {
            store::set_kind(&db, &id, "conversation")?;
        }
        store::set_participants(&db, &id, new.participants)?;
        store::set_people(&db, &id, &new.people)?;
        if new.titled {
            followup::set_titled(&db, &id)?;
        }
    }
    let stop = Arc::new(AtomicBool::new(false));
    activity().recording = Some((id.clone(), stop.clone()));
    // AP-13 : la pastille peut couper le morceau en cours et masquer la voix d’Alfred.
    let control = alfred::started(&id, &new.title);
    activity().busy.insert(id.clone(), 0.0);
    let (sender, receiver) = mpsc::unbounded_channel();
    let (prepared, transcriber_known) = tokio::sync::oneshot::channel();
    let (settled, system_known) = tokio::sync::oneshot::channel();
    let transcription = {
        let (state, id) = (state.clone(), id.clone());
        crate::blocking::spawn(async move {
            let transcriber = tokio::time::timeout(PREPARE_WAIT, transcriber)
                .await
                .unwrap_or_else(|_| Err(AppError::new("Le modèle de transcription ne répond pas : vérifiez-le dans Réglages › Modèles › Voir, entendre, chercher.")));
            if let Err(error) = &transcriber {
                add_notice(&state, &id, &no_transcription(error));
            }
            let _ = prepared.send(());
            transcribe_chunks(state, id, transcriber, receiver).await;
        })
    };
    let voices = {
        let (state, id, stop) = (state.clone(), id.clone(), stop.clone());
        crate::blocking::spawn(async move { if voices.await { diarize_live(state, id, stop).await } else { None } })
    };
    // Le fil de l’enregistrement n’est pas un fil de Tokio : il garde le runtime pour lancer la suite.
    let runtime = tokio::runtime::Handle::current();
    let recorder_state = state.clone();
    let recorder_id = id.clone();
    let cutter = match new.kind {
        Kind::Meeting => cutter::Cutter::default(),
        Kind::Conversation { silence_ms } => cutter::Cutter::cutting(chunker::Cutting::conversation(silence_ms)),
    };
    let recorder = std::thread::Builder::new().name("alfred-meeting-recorder".into()).spawn(move || {
        let result = record(&recorder_state, &recorder_id, opened, cutter, &stop, &sender, &control, settled);
        drop(sender);
        after_recording(&runtime, recorder_state, recorder_id, result, transcription, Some(voices));
    });
    if let Err(error) = recorder {
        activity().recording = None;
        activity().busy.remove(&id);
        alfred::ended(&id);
        let error = AppError::new(format!("Enregistrement impossible : {error}."));
        set_status(state, &id, "failed", Some(&error.message));
        return Err(error);
    }
    changed(state, &id);
    // AP-10 : l’enregistrement se voit dans la pastille, avec les niveaux du son, jusqu’à son arrêt.
    crate::pill::activities::meeting_started(state, &id, &new.title, new.kind != Kind::Meeting);
    let _ = tokio::time::timeout(KNOWN_WAIT, async { tokio::join!(transcriber_known, system_known) }).await;
    store::get(&*db(state)?, &id)
}

fn no_transcription(error: &AppError) -> String {
    format!("Transcription impossible : {}", error.message)
}

/// Après la boucle d’enregistrement, sur son fil (hors de Tokio) : la réunion passe en transcription, puis la
/// séparation des voix part sur `runtime`. Sans lui, `tokio::spawn` panique ici, et en release (`panic = "abort"`)
/// la panique fermait Alfred à chaque arrêt d’un enregistrement.
fn after_recording(
    runtime: &tokio::runtime::Handle,
    state: Arc<AppState>,
    id: String,
    result: Result<(), String>,
    transcription: tokio::task::JoinHandle<()>,
    voices: Option<LiveVoices>,
) -> tokio::task::JoinHandle<()> {
    if let Err(error) = &result {
        add_notice(&state, &id, &format!("Enregistrement interrompu : {error}"));
    }
    activity().recording.take_if(|(current, _)| *current == id);
    alfred::ended(&id);
    keep_sound_until(&state, &id, chrono::Utc::now() + chrono::Duration::days(SOUND_KEPT_DAYS));
    // Dite tout de suite : l’analyse d’une heure peut durer.
    let kept = crate::pill::live::recorded(&id).unwrap_or_else(|| crate::i18n::tr("Réunion gardée."));
    crate::pill::followup::kept(&state, &id, &kept);
    followup::mark_pending(&state, &id);
    crate::pill::activities::meeting_ended(&state, &id);
    set_status(&state, &id, "transcribing", None);
    let _runtime = runtime.enter();
    crate::blocking::spawn(async move {
        let _ = transcription.await;
        finish(state.clone(), id.clone(), voices).await;
        followup::run(state, id).await;
    })
}

/// Une conversation : son son s’efface à `until`. Une réunion n’est pas touchée (la requête ne lit que les conversations).
fn keep_sound_until(state: &AppState, id: &str, until: chrono::DateTime<chrono::Utc>) {
    if let Ok(db) = db(state) {
        let _ = store::set_audio_until(&db, id, &until.to_rfc3339());
    }
}

/// Efface le son des conversations finies depuis plus de [`SOUND_KEPT_DAYS`] jours à `now`. Le texte et les voix gardées
/// restent. Rend leur nombre.
pub(crate) fn erase_old_sound(state: &AppState, now: chrono::DateTime<chrono::Utc>) -> AppResult<usize> {
    let conversations = store::conversations_with_sound(&*db(state)?)?;
    let mut erased = 0;
    for (id, created, duration_ms, until) in conversations {
        // Fermé pendant l’enregistrement : la date se compte depuis la fin, lue dans la base.
        let until = until.and_then(|text| chrono::DateTime::parse_from_rfc3339(&text).ok()).map(|at| at.with_timezone(&chrono::Utc)).or_else(|| {
            let started = chrono::DateTime::parse_from_rfc3339(&created).ok()?.with_timezone(&chrono::Utc);
            Some(started + chrono::Duration::milliseconds(duration_ms) + chrono::Duration::days(SOUND_KEPT_DAYS))
        });
        if !until.is_some_and(|until| until <= now) || activity().busy.contains_key(&id) {
            continue;
        }
        let folder = dir(state, &id);
        let files = [folder.join("audio.wav"), folder.join("tracks.wav")];
        if files.iter().any(|file| file.exists()) {
            files.iter().for_each(|file| crate::best_effort::remove_file(file));
            erased += 1;
            changed(state, &id);
        }
    }
    Ok(erased)
}

/// Les deux pistes, entrelacées : micro à gauche, son du système à droite.
fn write_tracks(tracks: &mut audio_file::Writer, mic: &[f32], system: &[f32]) -> Result<(), hound::Error> {
    mic.iter().zip(system).try_for_each(|(mic, system)| tracks.write_sample(audio_file::to_i16(*mic)).and_then(|()| tracks.write_sample(audio_file::to_i16(*system))))
}

/// La boucle d’enregistrement : toutes les 100 ms, mélange, écrit et découpe. Rend à l’arrêt.
fn record(
    state: &AppState,
    id: &str,
    mut opened: capture::Opened,
    mut cutter: cutter::Cutter,
    stop: &AtomicBool,
    chunks: &mpsc::UnboundedSender<Item>,
    control: &alfred::Control,
    settled: tokio::sync::oneshot::Sender<()>,
) -> Result<(), String> {
    let mut mix = audio_file::create(&audio_path(state, id), 1)?;
    let mut tracks = audio_file::create(&dir(state, id).join("tracks.wav"), 2)?;
    // Le micro sans l’écho des haut-parleurs, et le son du système au même instant, un peu en retard sur le mélange.
    let mut echo = echo::Echo::default();
    let (mut clean, mut far) = (Vec::new(), Vec::new());
    let mut total = 0u64;
    let mut last_flush = Instant::now();
    let mut last_reported_error = 0;
    // Le son du système rejoint l’enregistrement dès qu’il s’ouvre ; son absence se dit, le micro continue.
    let mut system: Option<capture::Queue> = None;
    let mut settled = Some(settled);
    let mut silent_system = 0u64;
    let (mut mic_at, mut mic_lost, mut mic_heard, mut silent_mic) = (Instant::now(), false, true, 0u64);
    let result = loop {
        std::thread::sleep(Duration::from_millis(100));
        let stopping = stop.load(Ordering::SeqCst);
        if let Some(answer) = opened.system_ready() {
            match answer {
                Ok(queue) => system = Some(queue),
                Err(reason) => add_notice(state, id, &crate::i18n::fr(format!("Son du système non enregistré ({reason}) : seul le micro l’est. {}", capture::system_help()))),
            }
            if let Some(settled) = settled.take() {
                let _ = settled.send(());
            }
        }
        let (mut mic, mut other) = capture::drain(&opened.mic, system.as_ref());
        if !mic.is_empty() || !other.is_empty() {
            // AP-185 : le gardien des verrous ne redémarre pas pendant un enregistrement qui avance.
            crate::watchman::recording_beat();
        }
        // Un micro perdu n’arrête pas la réunion : le reste s’enregistre, l’utilisateur le sait, et il se rouvre seul.
        if !mic.is_empty() {
            mic_at = Instant::now();
            if mic_lost {
                mic_lost = false;
                log::info!("Réunion {id} : le micro est revenu");
            }
        } else if mic_at.elapsed() >= MIC_LOST {
            if !mic_lost {
                mic_lost = true;
                log::warn!("Réunion {id} : le micro ne donne plus de son");
                add_notice(state, id, &crate::i18n::fr(format!("Le micro a cessé de donner du son pendant l’écoute : Alfred le rouvre dès qu’il répond. {}", capture::mic_help())));
            }
            opened.reopen_mic();
            (mic, other) = capture::drain_without_mic(system.as_ref());
        }
        silent_mic = if capture::rms(&mic) < 1e-6 { silent_mic + mic.len() as u64 } else { 0 };
        let heard = !mic_lost && silent_mic < MIC_SILENT;
        if heard != mic_heard {
            mic_heard = heard;
            crate::pill::activities::meeting_mic(state, id, heard);
        }
        // AP-13 : coupe demandée par la pastille, et silence à la place de la voix d’Alfred.
        control.tick(&mut cutter, total, &mut mic, &mut other, &mut |item| {
            let _ = chunks.send(item);
        });
        let mixed = capture::mix(&mic, &other);
        clean.clear();
        far.clear();
        echo.push(&mic, &other, &mut clean, &mut far);
        if cutter.waiting() {
            echo.hurry(&mut clean, &mut far);
        }
        let mut write = || -> Result<(), hound::Error> {
            for sample in &mixed {
                mix.write_sample(audio_file::to_i16(*sample))?;
            }
            write_tracks(&mut tracks, &clean, &far)
        };
        if let Err(error) = write() {
            break Err(format!("écriture du son impossible : {error}"));
        }
        total += mixed.len() as u64;
        if system.is_some() && capture::rms(&other) < 1e-6 {
            silent_system += mixed.len() as u64;
        }
        let done = cutter.push(&clean, &far);
        if !done.is_empty() || last_flush.elapsed() > Duration::from_secs(5) {
            // Le morceau doit être sur le disque avant que la transcription le relise.
            if let Err(error) = mix.flush().and_then(|()| tracks.flush()) {
                break Err(format!("écriture du son impossible : {error}"));
            }
            last_flush = Instant::now();
        }
        for item in done {
            let _ = chunks.send(item);
        }
        live::emit(state, LEVEL, json!({ "id": id, "mic": capture::rms(&mic), "system": capture::rms(&other), "heard": heard, "elapsedMs": total * 1000 / SAMPLE_RATE }));
        let errors = opened.errors.lock().map(|errors| errors.clone()).unwrap_or_default();
        if errors.len() > last_reported_error {
            last_reported_error = errors.len();
            log::warn!("Réunion {id} : {}", errors.join(" ; "));
        }
        if stopping {
            break Ok(());
        }
    };
    opened.stop();
    clean.clear();
    far.clear();
    echo.finish(&mut clean, &mut far);
    let written = write_tracks(&mut tracks, &clean, &far);
    let mut last = cutter.push(&clean, &far);
    last.extend(cutter.finish());
    let finalized = written.and_then(|()| mix.finalize()).and_then(|()| tracks.finalize()).map_err(|error| format!("écriture du son impossible : {error}"));
    for item in last {
        let _ = chunks.send(item);
    }
    for (from, to) in &echo.unsure {
        let _ = chunks.send(Item::Unsure { from_ms: from * 1000 / SAMPLE_RATE, to_ms: to * 1000 / SAMPLE_RATE });
    }
    control.finish(total, &mut |item| {
        let _ = chunks.send(item);
    });
    if let Ok(db) = db(state) {
        let _ = store::set_duration(&db, id, total * 1000 / SAMPLE_RATE);
    }
    diarize::journal(
        &dir(state, id),
        &format!(
            "Enregistrement : {:.0} s, son du système {}, {}. {}",
            total as f64 / SAMPLE_RATE as f64,
            if system.is_some() { "enregistré" } else { "absent" },
            format_args!(
                "écho des haut-parleurs reconnu pendant {:.1} % du temps, micro réduit à cet écho pendant {:.1} %",
                echo.on_speakers as f64 * 100.0 / echo.total.max(1) as f64,
                echo.muted as f64 * 100.0 / echo.total.max(1) as f64
            ),
            diarize::track_levels(&audio_file::read_energies(&dir(state, id).join("tracks.wav"), 0, diarize::FRAME_SAMPLES).unwrap_or_default())
        ),
    );
    // Un son du système toujours nul pendant plus d’une minute : la permission est sans doute refusée (macOS rend
    // alors du silence au lieu d’une erreur).
    if system.is_some() && total > SAMPLE_RATE * 60 && silent_system * 10 >= total * 9 {
        add_notice(state, id, crate::i18n::fr("Le son du système est resté muet : si des participants parlaient en visio, autorisez Alfred dans Réglages du système → Confidentialité et sécurité → Enregistrement de l’écran et de l’audio du système."));
    }
    result.and(finalized)
}

/// « Arrêter » de l’activité de la pastille (AP-10) : comme le bouton de la page des réunions.
pub fn stop_recording_from_pill(state: &AppState) -> AppResult<Value> {
    stop_recording(state)
}

fn stop_recording(state: &AppState) -> AppResult<Value> {
    let Some((id, stop)) = activity().recording.clone() else {
        // Le micro s’ouvre encore : l’écoute s’abandonne.
        let opening: Vec<Arc<tokio::sync::Notify>> = openings().values().cloned().collect();
        if !opening.is_empty() {
            opening.iter().for_each(|opening| opening.notify_one());
            return Ok(json!({ "status": "cancelled" }));
        }
        return Err(AppError::new("Aucune réunion n’est en cours d’enregistrement."));
    };
    stop.store(true, Ordering::SeqCst);
    store::get(&*db(state)?, &id)
}

/// Importe un fichier audio ou vidéo : copie décodée en WAV, transcription pendant le décodage, puis voix.
async fn import(state: &Arc<AppState>, path: PathBuf, title: Option<String>) -> AppResult<Value> {
    if !path.is_file() {
        return Err(AppError::new(format!("Fichier introuvable : {}.", path.display())));
    }
    let settings = settings(state)?;
    let id = new_id();
    tokio::fs::create_dir_all(dir(state, &id)).await.map_err(|error| AppError::new(format!("Dossier des réunions inaccessible : {error}")))?;
    let titled = title.as_ref().is_some_and(|title| !title.trim().is_empty());
    let title = title
        .filter(|t| !t.trim().is_empty())
        .or_else(|| path.file_stem().map(|stem| stem.to_string_lossy().to_string()))
        .unwrap_or_else(|| default_title(&crate::i18n::tr("Import")));
    let model = transcription_model_id(state);
    store::create(&*db(state)?, &store::NewMeeting { id: &id, title: title.trim(), source: "import", status: "importing", language: &settings.language, model: &model })?;
    if titled {
        followup::set_titled(&*db(state)?, &id)?;
    }
    activity().busy.insert(id.clone(), 0.0);
    let (sender, receiver) = mpsc::unbounded_channel();
    let transcriber = providers::transcriber(state, &settings.language, || local_transcriber(state, &settings)).await.map(|(t, _)| t);
    let transcription = crate::blocking::spawn(transcribe_chunks(state.clone(), id.clone(), transcriber, receiver));
    let worker_state = state.clone();
    let worker_id = id.clone();
    crate::blocking::spawn(async move {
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
            result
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
    store::get(&*db(state)?, &id)
}

/// Relance la séparation des voix d’une réunion terminée.
fn rediarize(state: &Arc<AppState>, id: &str) -> AppResult<Value> {
    valid_id(id)?;
    let meeting = store::get(&*db(state)?, id)?;
    if activity().busy.contains_key(id) {
        return Err(AppError::new("Cette réunion est encore en cours de traitement."));
    }
    if meeting["status"] == "failed" {
        return Err(AppError::new("Cette réunion n’a pas de son exploitable."));
    }
    activity().busy.insert(id.to_string(), 0.0);
    if let Ok(db) = db(state) {
        let _ = store::set_notice(&db, id, None);
    }
    crate::blocking::spawn(finish(state.clone(), id.to_string(), None));
    Ok(meeting)
}

/// Plus grand nombre de participants accepté.
const MAX_PARTICIPANTS: u32 = 20;

fn check_participants(count: Option<u32>) -> AppResult<()> {
    match count {
        Some(count) if !(1..=MAX_PARTICIPANTS).contains(&count) => {
            Err(AppError::new(format!("Le nombre de participants va de 1 à {MAX_PARTICIPANTS}.")))
        }
        _ => Ok(()),
    }
}

/// Les personnes présentes : des voix enregistrées, chacune une fois. Une voix inconnue est refusée.
fn check_people(db: &rusqlite::Connection, people: Vec<String>) -> AppResult<Vec<String>> {
    let known: Vec<String> = store::voices(db)?.into_iter().map(|voice| voice.id).collect();
    let mut out: Vec<String> = Vec::new();
    for person in people {
        if !known.contains(&person) {
            return Err(AppError::new("Cette voix n’est pas enregistrée : choisissez parmi les voix connues."));
        }
        if !out.contains(&person) {
            out.push(person);
        }
    }
    Ok(out)
}

/// Ce que l’utilisateur dit d’une réunion pour guider la séparation des voix.
enum Hint {
    Participants(Option<u32>),
    People(Vec<String>),
}

/// Donne le nombre de participants (`None` l’oublie : la séparation ne rend pas plus de locuteurs) ou les personnes
/// présentes (vide : rien de dit). Une réunion prête est séparée de nouveau ; pendant l’enregistrement, la passe
/// suivante en tient compte.
async fn set_hint(state: &Arc<AppState>, id: String, hint: Hint) -> AppResult<Value> {
    if let Hint::Participants(count) = &hint {
        check_participants(*count)?;
    }
    let key = id.clone();
    let meeting = blocking(state, move |state| {
        valid_id(&key)?;
        let db = db(state)?;
        match hint {
            Hint::Participants(count) => store::set_participants(&db, &key, count)?,
            Hint::People(people) => {
                let people = check_people(&db, people)?;
                store::set_people(&db, &key, &people)?;
            }
        }
        store::get(&db, &key)
    })
    .await?;
    if meeting["status"] == "ready" && !activity().busy.contains_key(&id) {
        rediarize(state, &id)?;
    }
    changed(state, &id);
    blocking(state, move |state| get(state, &id)).await
}

fn get(state: &AppState, id: &str) -> AppResult<Value> {
    valid_id(id)?;
    let db = db(state)?;
    let mut meeting = store::get(&db, id)?;
    meeting["segments"] = json!(store::segments(&db, id)?);
    meeting["speakers"] = json!(store::speakers(&db, id)?);
    meeting["progress"] = json!(activity().busy.get(id).copied());
    followup::show(&db, id, &mut meeting)?;
    Ok(meeting)
}

fn list(state: &AppState) -> AppResult<Value> {
    let rows = store::list(&*db(state)?)?;
    let busy = activity().busy.clone();
    Ok(json!(rows
        .into_iter()
        .map(|mut row| {
            let progress = row["id"].as_str().and_then(|id| busy.get(id).copied());
            row["progress"] = json!(progress);
            if let Some(object) = row.as_object_mut() {
                object.remove("summary");
            }
            row
        })
        .collect::<Vec<_>>()))
}

fn delete(state: &AppState, id: &str) -> AppResult<Value> {
    valid_id(id)?;
    if activity().recording.as_ref().is_some_and(|(current, _)| current == id) {
        return Err(AppError::new("Arrêtez l’enregistrement avant de supprimer la réunion."));
    }
    if activity().busy.contains_key(id) {
        activity().cancelled.insert(id.to_string());
        return Err(AppError::new("Cette réunion est encore en cours de traitement : réessayez quand elle sera prête."));
    }
    let memory = followup::load(&*db(state)?, id).ok().flatten().and_then(|followup| followup.memory);
    store::delete(&*db(state)?, id)?;
    followup::forget(state, memory);
    crate::pill::hearing::forget(state, id);
    // Le son part à la corbeille du système, jamais définitivement.
    let folder = dir(state, id);
    if folder.exists() {
        if let Err(error) = trash::delete(&folder) {
            log::warn!("Réunion {id} : dossier pas mis à la corbeille ({error})");
        }
    }
    live::emit(state, CHANGED, json!({ "id": id, "deleted": true }));
    Ok(Value::Null)
}

/// Garde la voix d’un locuteur sous ce nom, pour la reconnaître aux réunions suivantes. Rend sa voix enregistrée.
///
/// Le dernier nommage fait foi : l’empreinte de la voix devient celle de ce locuteur, sans moyenne avec les précédentes.
/// Nommer de nouveau dans une réunion récente corrige une empreinte abîmée.
fn remember_voice(state: &AppState, db: &rusqlite::Connection, id: &str, speaker: i64, name: &str, mut embedding: Vec<f32>) -> AppResult<String> {
    diarize::cluster::normalize(&mut embedding);
    let voice = match store::voices(db)?.into_iter().find(|voice| voice.name.to_lowercase() == name.to_lowercase()) {
        Some(mut voice) => {
            diarize::journal(&dir(state, id), &replaced_line(&voice, &embedding, &format!("nommée sur le locuteur {}", speaker + 1)));
            voice.embedding = embedding;
            voice.samples += 1;
            voice.name = name.to_string();
            voice.source_meeting = Some(id.to_string());
            voice.source_speaker = Some(speaker);
            voice
        }
        None => store::Voice {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.to_string(),
            embedding,
            samples: 1,
            source_meeting: Some(id.to_string()),
            source_speaker: Some(speaker),
        },
    };
    store::save_voice(db, &voice)?;
    keep_voice_clip(state, db, &voice.id, id, speaker, true)?;
    Ok(voice.id)
}

/// Nomme un locuteur. `remember` : sa voix est enregistrée pour être reconnue aux réunions suivantes. Un nom déjà porté
/// par une autre voix de la réunion : c’est la même personne, les deux se rejoignent.
fn name_speaker(state: &AppState, id: &str, speaker: i64, name: &str, remember: bool) -> AppResult<Value> {
    valid_id(id)?;
    if speaker == alfred::ALFRED_SPEAKER {
        return Err(AppError::new("Ce passage est celui d’Alfred : il garde son nom."));
    }
    let db = db(state)?;
    let name = name.trim();
    identity::name_of(&db, id, speaker)?;
    let before = identity::Before::read(&db, id)?;
    let speaker = if name.is_empty() {
        identity::unname_voice(&db, id, speaker)?;
        speaker
    } else {
        identity::name_voice(&db, id, speaker, name, None)?.speaker.unwrap_or(speaker)
    };
    drop(db);
    naming::undoable(state, before);
    changed(state, id);
    if remember && !name.is_empty() {
        // Le nom est donné quoi qu’il arrive ; sans empreinte ni modèle sur ce poste, la voix ne se garde pas.
        naming::keep(state, id, speaker).map_err(|error| AppError::new(format!("Le nom est donné, mais la voix n’est pas gardée : {}", error.message)))?;
    }
    get(state, id)
}

/// Durée la plus longue d’un extrait de voix, en millisecondes.
const VOICE_SAMPLE_MS: u64 = 6_000;

/// Un extrait de la voix d’un locuteur, pour la reconnaître à l’oreille : jusqu’à 6 s au milieu de son plus long
/// passage (un passage coupé aux changements de locuteur n’a qu’une voix). PCM 16 bits, 16 kHz, mono, en base64 : la
/// page le joue avec l’API Web Audio.
fn voice_sample(state: &AppState, id: &str, speaker: i64) -> AppResult<Value> {
    valid_id(id)?;
    let (from, to, bytes) = speaker_clip(state, &*db(state)?, id, speaker, None)?;
    Ok(sample_value(from, to, &bytes))
}

/// Durée la plus longue d’une tranche de son lue par une page, en millisecondes.
const AUDIO_SLICE_MS: u64 = 60_000;

/// Une tranche du son d’une réunion, pour la réécouter : de `start` à `end` (millisecondes), 60 s au plus. `endMs` dit
/// où la tranche s’arrête vraiment : plus tôt que demandé à la fin du son ; après la fin, la tranche est vide.
fn audio_slice(state: &AppState, id: &str, start: u64, end: u64) -> AppResult<Value> {
    valid_id(id)?;
    let rate = SAMPLE_RATE / 1000;
    let end = end.min(start.saturating_add(AUDIO_SLICE_MS));
    let samples = audio_file::read_range(&audio_path(state, id), start.saturating_mul(rate), end.saturating_mul(rate)).map_err(AppError::new)?;
    let bytes: Vec<u8> = samples.iter().flat_map(|sample| audio_file::to_i16(*sample).to_le_bytes()).collect();
    Ok(sample_value(start, start + samples.len() as u64 / rate, &bytes))
}

/// Plus court, un passage ne suffit pas pour reconnaître une voix à l’oreille.
const CLEAR_MS: u64 = 1_500;

/// L’extrait d’un locuteur : `(début, fin, PCM 16 bits)`, le milieu de son plus long passage, 6 s au plus. `start` : le
/// passage qui commence là, s’il est à lui et assez long.
fn speaker_clip(state: &AppState, db: &rusqlite::Connection, id: &str, speaker: i64, start: Option<u64>) -> AppResult<(u64, u64, Vec<u8>)> {
    if speaker == alfred::ALFRED_SPEAKER {
        return Err(AppError::new("La voix d’Alfred n’est pas enregistrée dans la réunion : seule sa réponse écrite est gardée."));
    }
    let longest = store::segments(db, id)?
        .iter()
        .filter(|segment| segment["speaker"].as_i64() == Some(speaker))
        .map(|segment| (segment["startMs"].as_u64().unwrap_or(0), segment["endMs"].as_u64().unwrap_or(0)))
        .max_by_key(|(from, to)| {
            let length = to.saturating_sub(*from);
            (start == Some(*from) && length >= CLEAR_MS, length)
        });
    let (start, end) = longest.ok_or_else(|| AppError::new("Cette voix n’a pas encore de passage transcrit."))?;
    let length = end.saturating_sub(start).min(VOICE_SAMPLE_MS);
    let from = start + (end.saturating_sub(start) - length) / 2;
    let rate = SAMPLE_RATE / 1000;
    let samples = audio_file::read_range(&audio_path(state, id), from * rate, (from + length) * rate).map_err(AppError::new)?;
    let bytes: Vec<u8> = samples.iter().flat_map(|sample| audio_file::to_i16(*sample).to_le_bytes()).collect();
    Ok((from, from + length, bytes))
}

/// Un extrait tel que la page le joue (`playVoiceSample`).
fn sample_value(from: u64, to: u64, bytes: &[u8]) -> Value {
    use base64::Engine as _;
    json!({
        "startMs": from,
        "endMs": to,
        "sampleRate": SAMPLE_RATE,
        "pcm": base64::engine::general_purpose::STANDARD.encode(bytes),
    })
}

/// L’extrait gardé d’une voix connue : `<données d’Alfred>/meeting-voices/<voix>.pcm` (PCM 16 bits, 16 kHz, mono). Il
/// survit à la suppression de la réunion d’où il vient ; oublier la voix le supprime.
fn voice_clip_path(state: &AppState, voice: &str) -> AppResult<PathBuf> {
    if voice.is_empty() || !voice.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(AppError::new("Identifiant de voix invalide."));
    }
    Ok(state.data_dir.join("meeting-voices").join(format!("{voice}.pcm")))
}

/// Garde l’extrait du locuteur d’où vient l’empreinte d’une voix, écrit à côté puis renommé. Sans extrait possible
/// (aucun passage transcrit), l’ancien est retiré quand la voix change de source : il serait celui d’une autre prise.
fn keep_voice_clip(state: &AppState, db: &rusqlite::Connection, voice: &str, id: &str, speaker: i64, new_source: bool) -> AppResult<()> {
    let path = voice_clip_path(state, voice)?;
    match speaker_clip(state, db, id, speaker, None) {
        Ok((_, _, bytes)) => {
            let dir = path.parent().expect("dossier des voix");
            std::fs::create_dir_all(dir).map_err(|e| AppError::new(format!("Dossier des voix non créé : {e}")))?;
            let temporary = path.with_extension("pcm.tmp");
            std::fs::write(&temporary, &bytes).and_then(|()| std::fs::rename(&temporary, &path)).map_err(|e| AppError::new(format!("Extrait de voix non écrit : {e}")))?;
        }
        Err(error) => {
            log::warn!("Réunion {id} : extrait de la voix {voice} non gardé ({})", error.message);
            if new_source {
                crate::best_effort::remove_file(&path);
            }
        }
    }
    Ok(())
}

/// L’extrait gardé d’une voix connue, à jouer avec `playVoiceSample` (début et fin : 0 et sa durée).
fn known_voice_sample(state: &AppState, voice: &str) -> AppResult<Value> {
    let path = voice_clip_path(state, voice)?;
    let bytes = std::fs::read(&path).map_err(|_| AppError::new("Pas d’extrait de cette voix : nommez de nouveau cette personne dans une réunion pour en garder un."))?;
    let duration = bytes.len() as u64 / 2 * 1000 / SAMPLE_RATE;
    Ok(sample_value(0, duration, &bytes))
}

/// Renomme une voix connue, et les locuteurs qui la portent dans toutes les réunions. Un nom déjà pris par une autre
/// voix est refusé : deux voix ne fusionnent jamais sans le dire.
fn rename_voice(state: &AppState, voice: &str, name: &str) -> AppResult<Value> {
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::new("Donnez un nom à cette voix."));
    }
    let db = db(state)?;
    let voices = store::voices(&db)?;
    if !voices.iter().any(|v| v.id == voice) {
        return Err(AppError::new("Cette voix n’est plus connue."));
    }
    if voices.iter().any(|v| v.id != voice && v.name.to_lowercase() == name.to_lowercase()) {
        return Err(AppError::new(format!("« {name} » est déjà le nom d’une autre voix connue : choisissez un autre nom, ou oubliez l’autre voix.")));
    }
    store::rename_voice(&db, voice, name)?;
    drop(db);
    live::emit(state, CHANGED, json!({ "voices": true }));
    voices_list(state)
}

/// Oublie une voix connue et son extrait.
fn forget_known_voice(state: &AppState, voice: &str) -> AppResult<Value> {
    let path = voice_clip_path(state, voice)?;
    store::forget_voice(&*db(state)?, voice)?;
    crate::best_effort::remove_file(&path);
    live::emit(state, CHANGED, json!({ "voices": true }));
    voices_list(state)
}

/// Les voix connues : nom, nombre de nommages, date, réunion d’où vient l’empreinte (titre `null` si elle est
/// supprimée) et présence d’un extrait à écouter.
fn voices(state: &AppState) -> AppResult<Value> {
    voices_list(state)
}

fn voices_list(state: &AppState) -> AppResult<Value> {
    let list = store::voice_list(&*db(state)?)?;
    Ok(Value::Array(
        list.into_iter()
            .map(|mut voice| {
                let has = voice["id"].as_str().and_then(|id| voice_clip_path(state, id).ok()).is_some_and(|path| path.is_file());
                voice["hasSample"] = json!(has);
                voice
            })
            .collect(),
    ))
}

// ---------------------------------------------------------------------------------------------------------------
// Compte rendu et export
// ---------------------------------------------------------------------------------------------------------------

/// Le compte rendu doit avoir cette forme (celle du schéma demandé au modèle par la page).
fn check_summary(summary: &Value) -> AppResult<()> {
    let ok = summary["summary"].is_string()
        && summary["decisions"].as_array().is_some_and(|items| items.iter().all(Value::is_string))
        && summary["actions"].as_array().is_some_and(|items| items.iter().all(|a| a["task"].is_string()));
    if ok {
        Ok(())
    } else {
        Err(AppError::new("Compte rendu mal formé : il faut `summary`, `decisions` (textes) et `actions` (`owner`, `task`, `due`)."))
    }
}

pub(crate) fn clock(ms: i64) -> String {
    let seconds = ms / 1000;
    if seconds >= 3600 {
        format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
    } else {
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }
}

/// Les blocs du document exporté : en-tête, compte rendu, puis la transcription par locuteur.
pub fn export_blocks(meeting: &Value) -> Vec<crate::documents::Block> {
    use crate::documents::Block;
    let mut blocks = Vec::new();
    let speakers: std::collections::HashMap<i64, String> = meeting["speakers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| Some((s["speaker"].as_i64()?, s["name"].as_str()?.to_string())))
        .collect();
    let date = meeting["createdAt"].as_str().unwrap_or_default().get(..10).unwrap_or_default().to_string();
    let mut header = format!("Le {date}, durée {}", clock(meeting["durationMs"].as_i64().unwrap_or(0)));
    if !speakers.is_empty() {
        let mut names: Vec<&String> = speakers.values().collect();
        names.sort();
        header.push_str(&format!(". Participants : {}", names.iter().map(|n| n.as_str()).collect::<Vec<_>>().join(", ")));
    }
    blocks.push(Block::Paragraph { text: format!("{header}.") });
    let summary = &meeting["summary"];
    if summary.is_object() {
        blocks.push(Block::Heading { text: "Résumé".into(), level: 2 });
        blocks.push(Block::Paragraph { text: summary["summary"].as_str().unwrap_or_default().to_string() });
        let decisions: Vec<String> = summary["decisions"].as_array().into_iter().flatten().filter_map(|d| d.as_str().map(str::to_string)).collect();
        if !decisions.is_empty() {
            blocks.push(Block::Heading { text: "Décisions".into(), level: 2 });
            blocks.push(Block::List { items: decisions, ordered: false });
        }
        let actions: Vec<Vec<Value>> = summary["actions"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|a| vec![json!(a["owner"].as_str().unwrap_or("")), json!(a["task"].as_str().unwrap_or("")), json!(a["due"].as_str().unwrap_or(""))])
            .collect();
        if !actions.is_empty() {
            blocks.push(Block::Heading { text: "Actions".into(), level: 2 });
            blocks.push(Block::Table { columns: vec!["Qui".into(), "Quoi".into(), "Échéance".into()], rows: actions, widths: vec![1.0, 3.0, 1.0] });
        }
    }
    blocks.push(Block::Heading { text: "Transcription".into(), level: 2 });
    for segment in meeting["segments"].as_array().into_iter().flatten() {
        let who = segment["speaker"].as_i64().and_then(|s| speakers.get(&s)).map(|name| format!(" {name} :")).unwrap_or_default();
        blocks.push(Block::Paragraph { text: format!("[{}]{who} {}", clock(segment["startMs"].as_i64().unwrap_or(0)), segment["text"].as_str().unwrap_or_default()) });
    }
    blocks
}

/// Le document d’une réunion : nom de fichier, type et contenu.
fn export_bytes(state: &AppState, id: &str, format: &str) -> AppResult<(String, &'static str, Vec<u8>)> {
    let meeting = get(state, id)?;
    let title = meeting["title"].as_str().unwrap_or("Réunion").to_string();
    let blocks = export_blocks(&meeting);
    let (mime, bytes) = match format {
        "docx" => ("application/vnd.openxmlformats-officedocument.wordprocessingml.document", crate::office::render_docx(Some(&title), &blocks)?),
        "pdf" => ("application/pdf", crate::documents::render_pdf(Some(&title), &blocks)),
        "md" => ("text/markdown", markdown(&title, &blocks).into_bytes()),
        other => return Err(AppError::new(format!("Format d’export inconnu : {other} (docx, pdf ou md)."))),
    };
    let safe: String = title.chars().map(|c| if "\\/:*?\"<>|".contains(c) { '-' } else { c }).collect();
    Ok((format!("{}.{format}", safe.trim()), mime, bytes))
}

fn export(state: &AppState, id: &str, format: &str, path: &Path) -> AppResult<Value> {
    let (_, _, bytes) = export_bytes(state, id, format)?;
    std::fs::write(path, &bytes).map_err(|error| AppError::new(format!("Export impossible : {error}.")))?;
    Ok(json!({ "path": path, "bytes": bytes.len() }))
}

fn markdown(title: &str, blocks: &[crate::documents::Block]) -> String {
    use crate::documents::Block;
    let mut out = format!("# {title}\n\n");
    for block in blocks {
        match block {
            Block::Heading { text, level } => out.push_str(&format!("{} {text}\n\n", "#".repeat(usize::from(*level) + 1))),
            Block::Paragraph { text } => out.push_str(&format!("{text}\n\n")),
            Block::List { items, .. } => {
                items.iter().for_each(|item| out.push_str(&format!("- {item}\n")));
                out.push('\n');
            }
            Block::Table { columns, rows, .. } => {
                out.push_str(&format!("| {} |\n|{}|\n", columns.join(" | "), " --- |".repeat(columns.len())));
                for row in rows {
                    out.push_str(&format!("| {} |\n", row.iter().map(|v| v.as_str().unwrap_or_default().replace('|', "/")).collect::<Vec<_>>().join(" | ")));
                }
                out.push('\n');
            }
            Block::PageBreak => {}
        }
    }
    out
}

/// La transcription en texte, pour le compte rendu (locuteurs nommés, instants).
fn transcript_text(meeting: &Value) -> String {
    let speakers: std::collections::HashMap<i64, String> = meeting["speakers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| Some((s["speaker"].as_i64()?, s["name"].as_str()?.to_string())))
        .collect();
    meeting["segments"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|segment| {
            let who = segment["speaker"].as_i64().and_then(|s| speakers.get(&s)).cloned().unwrap_or_else(|| "?".into());
            format!("[{}] {who} : {}", clock(segment["startMs"].as_i64().unwrap_or(0)), segment["text"].as_str().unwrap_or_default())
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// ---------------------------------------------------------------------------------------------------------------
// Commandes
// ---------------------------------------------------------------------------------------------------------------

/// Une lecture sur un fil bloquant : la base ne retient jamais le fil de l’interface.
async fn blocking<T: Send + 'static>(state: &Arc<AppState>, work: impl FnOnce(&AppState) -> AppResult<T> + Send + 'static) -> AppResult<T> {
    let state = state.clone();
    tokio::task::spawn_blocking(move || work(&state)).await.map_err(|_| AppError::new("Réunions indisponibles."))?
}

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if let Some(result) = diarize::handle(state, command, args).await {
        return Some(result);
    }
    if let Some(result) = naming::handle(state, command, args).await {
        return Some(result);
    }
    let args = args.clone();
    let result = match command {
        "meetings.list" => blocking(state, list).await,
        "meetings.get" => match arg::<String>(&args, "id") {
            Ok(id) => blocking(state, move |state| get(state, &id)).await,
            Err(error) => Err(error),
        },
        "meetings.transcript" => match arg::<String>(&args, "id") {
            Ok(id) => blocking(state, move |state| get(state, &id).map(|m| json!({ "text": transcript_text(&m), "title": m["title"] }))).await,
            Err(error) => Err(error),
        },
        "meetings.search" => match arg::<String>(&args, "text") {
            Ok(text) => {
                let limit = opt_arg::<usize>(&args, "limit").ok().flatten().unwrap_or(50).min(200);
                blocking(state, move |state| store::search(&*db(state)?, &text, limit).map(Value::from)).await
            }
            Err(error) => Err(error),
        },
        "meetings.settings.get" | "meetings.models" => blocking(state, models).await,
        // Le modèle de transcription choisi ici est celui de Modèles d’IA : un seul pour la dictée et les réunions.
        "meetings.settings.set" => match arg::<Settings>(&args, "settings") {
            Ok(settings) => {
                let model = settings.model.clone();
                let current = blocking(state, move |state| save_settings(state, &settings).and_then(|()| models(state))).await;
                match current {
                    Ok(current) if !model.is_empty() && current["settings"]["model"] != model.as_str() => {
                        match crate::ai_local::choose_transcription(state, &model).await {
                            Ok(_) => blocking(state, models).await,
                            Err(error) => Err(error),
                        }
                    }
                    other => other,
                }
            }
            Err(error) => Err(error),
        },
        "meetings.model.download" => match arg::<String>(&args, "level") {
            Ok(level) => match crate::ai_local::write_wanted(state, Capability::Transcription, Some(&level)) {
                Ok(()) => crate::voice::dictation_models::download(state.clone(), &level, |state, level| async move {
                    // Le modèle téléchargé sert partout : dictée, réunions, fichiers.
                    if crate::voice::use_whisper_level(&state, level).await.is_ok() {
                        let _ = crate::ai_local::write_wanted(&state, Capability::Transcription, None);
                    }
                    state.emit("ai:local", json!({ "capability": "transcription" }));
                    live::emit(&state, CHANGED, json!({ "models": true }));
                })
                .and_then(|()| models(state)),
                Err(error) => Err(error),
            },
            Err(error) => Err(error),
        },
        "meetings.record.start" => match (opt_arg::<u32>(&args, "participants"), opt_arg::<Vec<String>>(&args, "people")) {
            (Ok(participants), Ok(people)) => {
                start_recording(state, opt_arg::<String>(&args, "title").ok().flatten(), participants, people.unwrap_or_default(), capture::open).await
            }
            (Err(error), _) | (_, Err(error)) => Err(error),
        },
        "meetings.participants.set" => match (arg::<String>(&args, "id"), opt_arg::<u32>(&args, "count")) {
            (Ok(id), Ok(count)) => set_hint(state, id, Hint::Participants(count)).await,
            (Err(error), _) | (_, Err(error)) => Err(error),
        },
        "meetings.people.set" => match (arg::<String>(&args, "id"), opt_arg::<Vec<String>>(&args, "people")) {
            (Ok(id), Ok(people)) => set_hint(state, id, Hint::People(people.unwrap_or_default())).await,
            (Err(error), _) | (_, Err(error)) => Err(error),
        },
        "meetings.record.stop" => blocking(state, stop_recording).await,
        "meetings.recording" => Ok(json!(activity().recording.as_ref().map(|(id, _)| id.clone()))),
        "meetings.import" => match arg::<String>(&args, "path") {
            Ok(path) => import(state, PathBuf::from(path), opt_arg::<String>(&args, "title").ok().flatten()).await,
            Err(error) => Err(error),
        },
        "meetings.rename" => match (arg::<String>(&args, "id"), arg::<String>(&args, "title")) {
            (Ok(id), Ok(title)) if !title.trim().is_empty() => blocking(state, move |state| {
                valid_id(&id)?;
                store::rename(&*db(state)?, &id, title.trim())?;
                followup::set_titled(&*db(state)?, &id)?;
                changed(state, &id);
                get(state, &id)
            })
            .await,
            (Err(error), _) | (_, Err(error)) => Err(error),
            _ => Err(AppError::new("Le titre ne peut pas être vide.")),
        },
        "meetings.delete" => match arg::<String>(&args, "id") {
            Ok(id) => blocking(state, move |state| delete(state, &id)).await,
            Err(error) => Err(error),
        },
        "meetings.followup" => match arg::<String>(&args, "id") {
            Ok(id) => followup::again(state, &id),
            Err(error) => Err(error),
        },
        // Les choix de la carte : les cochées partent, les autres sont écartées ; fermer les écarte toutes.
        "meetings.followup.accept" => match (arg::<String>(&args, "id"), opt_arg::<Vec<String>>(&args, "proposals")) {
            (Ok(id), Ok(checked)) => crate::pill::followup::accept(state, id, checked.unwrap_or_default()).await,
            (Err(error), _) | (_, Err(error)) => Err(error),
        },
        // « Envoyer à <personne> », depuis le compte rendu de la carte.
        "meetings.followup.mail" => match arg::<String>(&args, "id") {
            Ok(id) => crate::pill::followup::mail(state, id).await,
            Err(error) => Err(error),
        },
        "meetings.diarize" => match arg::<String>(&args, "id") {
            Ok(id) => rediarize(state, &id),
            Err(error) => Err(error),
        },
        "meetings.speaker.rename" => match (arg::<String>(&args, "id"), arg::<i64>(&args, "speaker"), arg::<String>(&args, "name")) {
            (Ok(id), Ok(speaker), Ok(name)) => {
                // Une empreinte de voix est une donnée biométrique : jamais gardée sans un oui.
                let remember = opt_arg::<bool>(&args, "remember").ok().flatten().unwrap_or(false);
                blocking(state, move |state| name_speaker(state, &id, speaker, &name, remember)).await
            }
            (Err(error), _, _) | (_, Err(error), _) | (_, _, Err(error)) => Err(error),
        },
        "meetings.voices.list" => blocking(state, voices).await,
        "meetings.voice.sample" => match (arg::<String>(&args, "id"), arg::<i64>(&args, "speaker")) {
            (Ok(id), Ok(speaker)) => blocking(state, move |state| voice_sample(state, &id, speaker)).await,
            (Err(error), _) | (_, Err(error)) => Err(error),
        },
        "meetings.audio" => match (arg::<String>(&args, "id"), arg::<u64>(&args, "startMs"), arg::<u64>(&args, "endMs")) {
            (Ok(id), Ok(start), Ok(end)) => blocking(state, move |state| audio_slice(state, &id, start, end)).await,
            (Err(error), _, _) | (_, Err(error), _) | (_, _, Err(error)) => Err(error),
        },
        "meetings.voices.forget" => match arg::<String>(&args, "voice") {
            Ok(voice) => blocking(state, move |state| forget_known_voice(state, &voice)).await,
            Err(error) => Err(error),
        },
        "meetings.voices.sample" => match arg::<String>(&args, "voice") {
            Ok(voice) => blocking(state, move |state| known_voice_sample(state, &voice)).await,
            Err(error) => Err(error),
        },
        "meetings.voices.rename" => match (arg::<String>(&args, "voice"), arg::<String>(&args, "name")) {
            (Ok(voice), Ok(name)) => blocking(state, move |state| rename_voice(state, &voice, &name)).await,
            (Err(error), _) | (_, Err(error)) => Err(error),
        },
        "meetings.summary.set" => match (arg::<String>(&args, "id"), arg::<Value>(&args, "summary")) {
            (Ok(id), Ok(summary)) => blocking(state, move |state| {
                valid_id(&id)?;
                check_summary(&summary)?;
                store::set_summary(&*db(state)?, &id, &summary)?;
                changed(state, &id);
                get(state, &id)
            })
            .await,
            (Err(error), _) | (_, Err(error)) => Err(error),
        },
        "meetings.export" => match (arg::<String>(&args, "id"), arg::<String>(&args, "format"), arg::<String>(&args, "path")) {
            (Ok(id), Ok(format), Ok(path)) => blocking(state, move |state| export(state, &id, &format, Path::new(&path))).await,
            (Err(error), _, _) | (_, Err(error), _) | (_, _, Err(error)) => Err(error),
        },
        // SDK : les réunions pour une page ou une fonction de module, avec l’accord de l’utilisateur. Lire, puis
        // enregistrer et modifier, sont deux accords distincts.
        command if command.starts_with("frame.meetings.") => frame(state, &command["frame.meetings.".len()..], args).await,
        _ => return None,
    };
    Some(result)
}

/// Méthodes du SDK (`meetings.*`) qui ne font que lire.
const READS: [&str; 10] = ["list", "get", "search", "watch", "models", "voices", "audio", "voiceSample", "knownVoiceSample", "recording"];
/// Méthodes qui enregistrent ou modifient.
const WRITES: [&str; 20] = [
    "followup", "start", "stop", "import", "importPaths", "rename", "remove", "diarize", "setParticipants", "setPeople", "nameSpeaker", "forgetVoice", "renameVoice", "setSummary", "export",
    "saveSettings", "downloadModel", "downloadDiarization", "transcript", "settings",
];

/// Une méthode du SDK : l’accord, puis la commande du cœur. Seuls les champs prévus passent (le cadre les a déjà
/// filtrés) ; un fichier se désigne par son identifiant dans les fichiers du module, jamais par un chemin.
async fn frame(state: &Arc<AppState>, method: &str, args: Value) -> AppResult<Value> {
    let subject: Subject = arg(&args, "subject")?;
    let method = method.to_string();
    if READS.contains(&method.as_str()) {
        crate::permissions::ensure(state, &subject, "meetings:read", crate::i18n::fr("vos réunions")).await?;
    } else if WRITES.contains(&method.as_str()) {
        crate::permissions::ensure(state, &subject, "meetings:read", crate::i18n::fr("vos réunions")).await?;
        crate::permissions::ensure(state, &subject, "meetings:write", crate::i18n::fr("enregistrer et modifier vos réunions")).await?;
    } else {
        return Err(AppError::new(format!("Méthode inconnue : meetings.{method}")));
    }
    let call = |command: &str, fields: Value| {
        let state = state.clone();
        let command = command.to_string();
        async move { Box::pin(handle(&state, &command, &fields)).await.unwrap_or_else(|| Err(AppError::new("Commande inconnue."))) }
    };
    let pick = |names: &[&str]| {
        let mut fields = serde_json::Map::new();
        for name in names {
            if let Some(value) = args.get(*name) {
                fields.insert((*name).to_string(), value.clone());
            }
        }
        Value::Object(fields)
    };
    match method.as_str() {
        "list" => call("meetings.list", json!({})).await,
        "get" => {
            let id: String = arg(&args, "id")?;
            blocking(state, move |state| {
                let mut meeting = get(state, &id)?;
                meeting["transcript"] = json!(transcript_text(&meeting));
                Ok(meeting)
            })
            .await
        }
        "search" => {
            let text: String = arg(&args, "text")?;
            let limit = opt_arg::<usize>(&args, "limit")?.unwrap_or(20).min(200);
            blocking(state, move |state| store::search(&*db(state)?, &text, limit).map(Value::from)).await
        }
        "watch" => {
            let after = opt_arg::<u64>(&args, "after")?.unwrap_or(0);
            let wait = opt_arg::<f64>(&args, "wait")?.unwrap_or(0.0).clamp(0.0, live::MAX_WAIT.as_secs_f64());
            Ok(live::watch(after, Duration::from_secs_f64(wait)).await)
        }
        "models" | "settings" => call("meetings.models", json!({})).await,
        "voices" => call("meetings.voices.list", json!({})).await,
        "audio" => call("meetings.audio", pick(&["id", "startMs", "endMs"])).await,
        "voiceSample" => call("meetings.voice.sample", pick(&["id", "speaker"])).await,
        "knownVoiceSample" => call("meetings.voices.sample", pick(&["voice"])).await,
        "recording" => call("meetings.recording", json!({})).await,
        "transcript" => call("meetings.transcript", pick(&["id"])).await,
        "start" => {
            let started = call("meetings.record.start", pick(&["title", "participants", "people"])).await?;
            // Lancé depuis une page : « Ouvrir » de l’activité de la pastille y mène (AP-10).
            if let (true, Some(id)) = (subject.kind == "page", started["id"].as_str()) {
                crate::pill::activities::meeting_page(state, id, &subject.reference);
            }
            Ok(started)
        }
        "stop" => call("meetings.record.stop", json!({})).await,
        "import" => {
            let file: String = arg(&args, "file")?;
            let space = state.space()?;
            let path = crate::module_files::path_of(&space, &subject.module, &file)?;
            let title = crate::module_files::info(&space, &subject.module, &file)
                .ok()
                .map(|info| Path::new(&info.name).file_stem().map(|stem| stem.to_string_lossy().to_string()).unwrap_or(info.name));
            let title: Option<String> = opt_arg::<String>(&args, "title")?.or(title);
            import(state, path, title).await
        }
        // Fichiers choisis par l’utilisateur dans le sélecteur que montre la coquille (`meetings.pick`) : le cadre
        // ne nomme jamais un chemin, et les fonctions n’ont pas cette méthode (`script_sdk`).
        "importPaths" => {
            let paths: Vec<String> = arg(&args, "paths")?;
            let mut created = Vec::new();
            for path in paths {
                created.push(import(state, PathBuf::from(path), None).await?);
            }
            Ok(Value::Array(created))
        }
        "rename" | "nameSpeaker" | "setSummary" => {
            let (command, fields) = match method.as_str() {
                "rename" => ("meetings.rename", pick(&["id", "title"])),
                "nameSpeaker" => ("meetings.speaker.rename", pick(&["id", "speaker", "name", "remember"])),
                _ => ("meetings.summary.set", pick(&["id", "summary"])),
            };
            // La réunion rendue a la même forme que `get` : avec sa transcription en texte.
            let mut meeting = call(command, fields).await?;
            meeting["transcript"] = json!(transcript_text(&meeting));
            Ok(meeting)
        }
        "remove" => call("meetings.delete", pick(&["id"])).await,
        "followup" => call("meetings.followup", pick(&["id"])).await,
        "diarize" => call("meetings.diarize", pick(&["id"])).await,
        "setParticipants" => call("meetings.participants.set", pick(&["id", "count"])).await,
        "setPeople" => call("meetings.people.set", pick(&["id", "people"])).await,
        "forgetVoice" => call("meetings.voices.forget", pick(&["voice"])).await,
        "renameVoice" => call("meetings.voices.rename", pick(&["voice", "name"])).await,
        "saveSettings" => call("meetings.settings.set", pick(&["settings"])).await,
        "downloadModel" => call("meetings.model.download", pick(&["level"])).await,
        "downloadDiarization" => call("meetings.diarization.download", json!({})).await,
        // Export : un fichier du module, que la page ouvre ou enregistre ailleurs (`files.open`, `files.export`).
        _ => {
            let id: String = arg(&args, "id")?;
            let format: String = arg(&args, "format")?;
            let module = subject.module.clone();
            blocking(state, move |state| {
                let (name, mime, bytes) = export_bytes(state, &id, &format)?;
                let space = state.space()?;
                Ok(json!(crate::module_files::save(&space, &module, &name, Some(mime), &bytes)?))
            })
            .await
        }
    }
}

/// Le démarrage passe d’abord : les empreintes effacées quittent la base après le premier affichage.
const PRINTS_AFTER_START: Duration = Duration::from_secs(10);

/// Au démarrage d’Alfred : une réunion restée « en cours » (Alfred fermé pendant un enregistrement ou un
/// traitement) garde son son ; elle est marquée prête avec un message, et sa séparation des voix peut être relancée.
pub fn start(state: Arc<AppState>) {
    diarize::ensure_after_startup(&state);
    crate::blocking::spawn(async move {
        let state2 = state.clone();
        let _ = tokio::task::spawn_blocking(move || -> AppResult<()> {
            let db = db(&state2)?;
            for meeting in store::list(&db)? {
                let status = meeting["status"].as_str().unwrap_or_default();
                if matches!(status, "recording" | "importing" | "transcribing" | "diarizing") {
                    let id = meeting["id"].as_str().unwrap_or_default();
                    let duration = audio_file::samples(&audio_path(&state2, id)) * 1000 / SAMPLE_RATE;
                    store::set_duration(&db, id, duration)?;
                    store::set_status(&db, id, "ready", None)?;
                    identity::drop_prints(&db, id)?;
                    store::set_notice(&db, id, Some(crate::i18n::fr("Alfred a été fermé pendant le traitement : la transcription s’arrête là où elle en était. Le son est gardé ; relancez la séparation des voix si besoin.")))?;
                }
            }
            Ok(())
        })
        .await;
        tokio::time::sleep(PRINTS_AFTER_START).await;
        let sounds = state.clone();
        crate::blocking::spawn(async move {
            loop {
                let state = sounds.clone();
                if let Ok(Err(error)) = tokio::task::spawn_blocking(move || erase_old_sound(&state, chrono::Utc::now())).await {
                    log::warn!("Son des conversations non effacé, nouvel essai demain ({})", error.message);
                }
                tokio::time::sleep(Duration::from_secs(24 * 3600)).await;
            }
        });
        followup::resume(&state);
        let state3 = state.clone();
        let erased = tokio::task::spawn_blocking(move || identity::erase_old_prints(&*db(&state3)?)).await;
        match erased {
            Ok(Ok(Some(count))) if count > 0 => log::info!("Réunions d’avant : {count} empreintes de voix retirées ; les voix gardées exprès restent. Leurs dernières traces quittent le fichier de la base au prochain démarrage"),
            Ok(Err(error)) => log::warn!("Réunions d’avant : empreintes non effacées, Alfred réessaiera au prochain démarrage ({})", error.message),
            _ => {}
        }
    });
}

#[cfg(test)]
pub(crate) mod tests;

// En fin de fichier : `rust-messages.mjs` arrête de lire au premier module de test.
#[cfg(test)]
mod banc;
