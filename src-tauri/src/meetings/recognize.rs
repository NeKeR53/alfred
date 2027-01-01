//! Reconnaître la voix de l’utilisateur parmi les voix gardées, et renommer une voix d’une réunion.

use super::adapters::system_user::user_name;
use super::api::{cosine, is_user, KeptVoice, Moment, NOT_HIM};
use super::adapters::store;
use super::folder::audio_path;
use super::stored::db;
use super::{asking, diarize, naming};
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

/// La piste, l’instant : en dessous de cette durée, un extrait ne donne pas d’empreinte.
const MIN_PRINT_MS: u64 = 1_000;

/// Les voix gardées ; aucune si la base ne répond pas.
fn kept(state: &AppState) -> Vec<KeptVoice> {
    db(state).ok().and_then(|db| store::voices(&db).ok()).unwrap_or_default()
}

/// L’empreinte de la voix entendue sur cette piste entre ces instants. Calcul bloquant.
pub(super) fn print(state: &AppState, meeting: &str, track: usize, start_ms: u64, end_ms: u64) -> AppResult<Vec<f32>> {
    let range = [[start_ms * 16, end_ms * 16]];
    diarize::print(state, &audio_path(state, meeting), Some(track), &range)
}

/// La voix gardée de l’utilisateur, et celles des autres avec leur nom.
pub(super) fn split(state: &AppState) -> (Option<Vec<f32>>, Vec<(String, Vec<f32>)>) {
    let user = user_name();
    let voices = kept(state);
    let mine = voices.iter().find(|voice| is_user(&voice.name, &user)).map(|voice| voice.embedding.clone());
    let others = voices.into_iter().filter(|voice| !is_user(&voice.name, &user)).map(|voice| (voice.name, voice.embedding)).collect();
    (mine, others)
}

/// Est-ce la voix d’une autre personne ? Sans empreinte sûre, c’est la sienne. Calcul bloquant.
pub(super) fn another(state: &AppState, meeting: &str, track: usize, start_ms: u64, end_ms: u64) -> bool {
    if end_ms.saturating_sub(start_ms) < MIN_PRINT_MS {
        return false;
    }
    let user = user_name();
    let Some(his) = kept(state).into_iter().find(|voice| is_user(&voice.name, &user)) else { return false };
    print(state, meeting, track, start_ms, end_ms).is_ok_and(|print| cosine(&print, &his.embedding) < NOT_HIM)
}

/// Remplacer un nom : annuler le dernier nommage, puis donner le nouveau. Sans l’état d’avant (un autre geste depuis),
/// le nouveau nom remplace quand même l’ancien.
pub(super) fn give_instead(state: &AppState, meeting: &str, at: Moment, name: &str) -> AppResult<()> {
    let _ = naming::undo(state, meeting);
    asking::give(state, meeting, at, name)
}
