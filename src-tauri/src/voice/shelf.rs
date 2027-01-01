//! Le rangement des voix : leurs fichiers, leurs noms, les brouillons.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, Once, PoisonError};

use super::adapters::disk;
use super::api::{words, ALFRED};
use super::stored::voice_dir;
use super::voice_sound::RATE;
use super::LibraryVoice;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

const MAX_NAME: usize = 40;

pub(super) const DRAFT: &str = "draft-";

pub(super) fn dir(state: &AppState) -> PathBuf {
    voice_dir(state).join("voices")
}

pub(super) fn file_of(state: &AppState, id: &str) -> PathBuf {
    dir(state).join(format!("{id}.wav"))
}

pub(super) fn write_wav(path: &Path, samples: &[f32]) -> AppResult<()> {
    disk::write_wav(path, RATE, samples).map_err(|fault| match fault {
        disk::WriteFault::Folder(error) => error.into(),
        disk::WriteFault::Wav(error) => AppError::new(format!("La voix n’a pas été écrite : {error}.")),
    })
}

pub(super) fn new_id() -> String {
    format!("v{}", &uuid::Uuid::new_v4().simple().to_string()[..12])
}

/// Un nom libre : « Ma voix », « Ma voix 2 »…
pub(super) fn free_name(voices: &[LibraryVoice], wanted: &str, of: Option<&str>) -> String {
    let wanted: String = wanted.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_NAME).collect();
    let taken = |name: &str| {
        let name = words(name);
        name == [ALFRED] || voices.iter().any(|voice| Some(voice.id.as_str()) != of && words(&voice.name) == name)
    };
    if !taken(&wanted) {
        return wanted;
    }
    (2..).map(|rank| format!("{wanted} {rank}")).find(|name| !taken(name)).unwrap_or(wanted)
}

/// Une écriture des réglages de la voix à la fois.
static EDIT: Mutex<()> = Mutex::new(());

pub(super) fn locked() -> std::sync::MutexGuard<'static, ()> {
    EDIT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Au démarrage, une fois : les brouillons d’avant sont retirés.
pub(super) fn startup(state: &AppState) {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| disk::sweep(&dir(state), DRAFT));
}

/// Arrête l’écoute d’un brouillon.
pub(super) static STOP_PLAY: AtomicBool = AtomicBool::new(false);

pub(super) fn stop_play() {
    STOP_PLAY.store(true, Ordering::SeqCst);
}
