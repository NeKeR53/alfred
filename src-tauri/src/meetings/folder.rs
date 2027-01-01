//! Le dossier et le son d’une réunion.

use std::path::PathBuf;

use crate::kernel::state::AppState;

pub(super) const SAMPLE_RATE: u64 = 16_000;

pub(super) fn dir(state: &AppState, id: &str) -> PathBuf {
    state.data_dir.join("meetings").join(id)
}

pub fn audio_path(state: &AppState, id: &str) -> PathBuf {
    dir(state, id).join("audio.wav")
}

pub(super) fn unreadable_sound(error: std::io::Error) -> String {
    crate::kernel::i18n::fr(format!("lecture du son impossible : {error}"))
}
