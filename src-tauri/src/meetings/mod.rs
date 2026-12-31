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

mod adapters;
pub mod api;
pub mod provide;
mod recognize;
mod suite;

use crate::meetings::api::MeetingScreen;
use adapters::{files, store};
pub use adapters::audio_file;
pub(crate) use adapters::store::migrate;
#[cfg(test)]
pub(crate) use adapters::store::voices as saved_voices;
pub(crate) use api::clock;

pub mod alfred;
pub mod asking;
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
pub mod replay;
pub mod providers;
pub mod scrub;
pub mod words;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::mpsc;

use crate::accounts::api::{Consents, Subject};
use crate::ai::api::{Capability, Engines, LocalModels, Provider};
use crate::documents::api::{Block, Writing};
use crate::functions::api::ModuleData;
use crate::kernel::contracts::user::{Activity as Signs, MeetingSign};
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::state::AppState;
use crate::voice::api::{missing_model_message, Dictation, DictationChoice, Transcribed, Transcriber, Word};

use alfred::Item;
use chunker::Chunker;
use providers::Diarization;

mod preferences;
use self::preferences::*;
pub use self::preferences::{Settings, settings};
pub(crate) use self::preferences::transcription_model;
mod listening;
use self::listening::*;
#[cfg(test)]
pub(crate) use self::listening::ONE_RECORDING;
pub(crate) use self::listening::{Kind, start_recording, start_recording_of};
pub use self::listening::stop_recording_from_pill;
mod recording;
use self::recording::*;
mod transcribing;
use self::transcribing::*;
mod separating;
use self::separating::*;
mod speakers;
use self::speakers::*;
pub use self::speakers::{Names, apply_diarization, recognize};
mod known_voices;
use self::known_voices::*;
mod importing;
use self::importing::*;
mod library;
use self::library::*;
pub(crate) use self::library::{SOUND_KEPT_DAYS, erase_old_sound};
mod minutes;
use self::minutes::*;
mod commands;
pub use self::commands::handle;

pub const CHANGED: &str = "meetings:changed";
pub const SEGMENT: &str = "meetings:segment";
pub const LEVEL: &str = "meetings:level";
/// Une voix enregistrée est reconnue au-dessus de cette similarité cosinus avec l’empreinte d’un locuteur.
pub use api::VOICE_MATCH;
/// Seuil de reconnaissance quand l’utilisateur a dit qui est présent : on ne compare qu’à ces voix-là, avec moins de
/// risque de confondre deux personnes, donc on peut accepter une empreinte un peu plus éloignée (autre micro, autre
/// pièce, écho des haut-parleurs).
pub const EXPECTED_VOICE_MATCH: f32 = 0.5;
const SAMPLE_RATE: u64 = 16_000;

#[track_caller]
fn db(state: &AppState) -> AppResult<crate::kernel::held::Guard<'_, crate::kernel::Base>> {
    state.app_db()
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

fn unreadable_sound(error: std::io::Error) -> String {
    crate::kernel::i18n::fr(format!("lecture du son impossible : {error}"))
}

fn not_found() -> AppError {
    AppError::new("Cette réunion n’existe plus.")
}

/// Une écriture qui n’a touché aucune ligne : la réunion n’existe plus.
fn still_there(changed: bool) -> AppResult<()> {
    changed.then_some(()).ok_or_else(not_found)
}

/// La réunion telle que la page la lit.
fn meeting_of(db: &crate::kernel::Base, id: &str) -> AppResult<Value> {
    store::get(db, id)?.ok_or_else(not_found)
}

fn known_people(db: &crate::kernel::Base, id: &str) -> AppResult<Vec<String>> {
    store::people(db, id)?.ok_or_else(not_found)
}

fn known_participants(db: &crate::kernel::Base, id: &str) -> AppResult<Option<usize>> {
    store::participants(db, id)?.ok_or_else(not_found)
}

/// L’empreinte d’un locuteur de la réunion, s’il en a une.
fn voice_print(db: &crate::kernel::Base, id: &str, speaker: i64) -> AppResult<Option<Vec<f32>>> {
    store::speaker_embedding(db, id, speaker)?.ok_or_else(|| AppError::new("Ce locuteur n’existe pas dans la réunion."))
}

fn valid_id(id: &str) -> AppResult<()> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(not_found());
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
fn activity() -> crate::kernel::held::Guard<'static, Activity> {
    activity_lock().lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn activity_lock() -> &'static crate::kernel::held::Mutex<Activity> {
    static ACTIVITY: OnceLock<crate::kernel::held::Mutex<Activity>> = OnceLock::new();
    ACTIVITY.get_or_init(|| crate::kernel::held::Mutex::new("réunions", Activity::default()))
}

/// Gel d’essai (copie isolée, AP-185) : le tenir sans le rendre.
pub(crate) fn freeze() -> ! {
    let _activity = activity_lock().lock();
    crate::kernel::liveness::forever()
}

/// Pris, et d’où (gardien des verrous, AP-185) ? Sans l’attendre.
pub(crate) fn taken() -> Option<crate::kernel::held::Taken> {
    activity_lock().taken()
}

fn changed(state: &AppState, id: &str) {
    live::emit(state, CHANGED, json!({ "id": id }));
    state.port::<dyn MeetingScreen>().meeting_changed(state, id);
}

fn set_status(state: &AppState, id: &str, status: &str, error: Option<&str>) {
    if let Ok(db) = db(state) {
        let _ = store::set_status(&db, id, status, error);
    }
    changed(state, id);
}

fn add_notice(state: &AppState, id: &str, notice: &str) {
    if let Ok(db) = db(state) {
        let current: Option<String> = meeting_of(&db, id).ok().and_then(|m| m["notice"].as_str().map(str::to_string));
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

fn new_id() -> String {
    let now = chrono::Local::now();
    format!("{}-{}", now.format("%Y%m%d-%H%M%S"), &uuid::Uuid::new_v4().simple().to_string()[..6])
}

fn default_title(prefix: &str) -> String {
    // Titre gardé tel quel : écrit dans la langue choisie au moment de l’enregistrement.
    crate::kernel::i18n::tr(&format!("{prefix} du {}", chrono::Local::now().format("%d/%m/%Y à %H:%M")))
}

// ---------------------------------------------------------------------------------------------------------------
// Commandes
// ---------------------------------------------------------------------------------------------------------------

/// Une lecture sur un fil bloquant : la base ne retient jamais le fil de l’interface.
async fn blocking<T: Send + 'static>(state: &Arc<AppState>, work: impl FnOnce(&AppState) -> AppResult<T> + Send + 'static) -> AppResult<T> {
    let state = state.clone();
    tokio::task::spawn_blocking(move || work(&state)).await.map_err(|_| AppError::new("Réunions indisponibles."))?
}

/// Le démarrage passe d’abord : les empreintes effacées quittent la base après le premier affichage.
const PRINTS_AFTER_START: Duration = Duration::from_secs(10);

/// Au démarrage d’Alfred : une réunion restée « en cours » (Alfred fermé pendant un enregistrement ou un
/// traitement) garde son son ; elle est marquée prête avec un message, et sa séparation des voix peut être relancée.
pub fn start(state: Arc<AppState>) {
    diarize::ensure_after_startup(&state);
    crate::kernel::blocking::spawn(async move {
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
                    store::set_notice(&db, id, Some(crate::kernel::i18n::fr("Alfred a été fermé pendant le traitement : la transcription s’arrête là où elle en était. Le son est gardé ; relancez la séparation des voix si besoin.")))?;
                }
            }
            Ok(())
        })
        .await;
        tokio::time::sleep(PRINTS_AFTER_START).await;
        let sounds = state.clone();
        crate::kernel::blocking::spawn(async move {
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
#[path = "banc_tests.rs"]
mod banc;
