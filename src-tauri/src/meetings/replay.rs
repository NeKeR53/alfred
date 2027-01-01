//! Réécouter la voix de quelqu’un : le cœur joue l’extrait, pour la carte, la pastille et les agents. Un seul extrait à la
//! fois ; ouvrir le micro ou demander un autre extrait coupe celui qui joue.
//!
//! Pendant une réunion, la prise du son du système entend aussi l’extrait. Rien n’est mis en silence : les autres parlent
//! peut-être en même temps. Le passage qui ne fait que répéter l’extrait n’est pas écrit ([`repeats`]).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::adapters::{files, store};
use super::alfred;
use super::clips::{speaker_clip, voice_clip_path};
use super::folder::SAMPLE_RATE;
use super::stored::{db, valid_id};
use crate::voice::api::Speech;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

/// `{ id, speaker, voice, playing, durationMs, text, error }` : l’extrait commence, ou s’arrête.
pub const EVENT: &str = "meetings:sample";
/// Pendant une réunion, l’extrait est plus court : on n’écoute pas deux choses longtemps.
const LIVE_MS: u64 = 4_000;
/// La prise du son du système est en retard sur le haut-parleur.
const LATE_MS: u64 = 1_500;

/// De qui est l’extrait.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// `start` : le passage à faire réécouter, s’il est assez long.
    Speaker { meeting: String, speaker: i64, start: Option<u64> },
    /// Une voix gardée, avec son extrait.
    Known(String),
}

static PLAYING: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);
/// Ce qui a été réécouté pendant la réunion en cours : `(réunion, début, fin, mots)`.
static HEARD: Mutex<Vec<(String, u64, u64, Vec<String>)>> = Mutex::new(Vec::new());

fn lock<T>(slot: &'static Mutex<T>) -> std::sync::MutexGuard<'static, T> {
    slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Joue l’extrait et rend la main tout de suite ; la fin arrive par [`EVENT`].
pub fn play(state: &Arc<AppState>, source: Source) -> AppResult<Value> {
    let (mut pcm, text) = match &source {
        Source::Speaker { meeting, speaker, start } => {
            valid_id(meeting)?;
            let db = db(state)?;
            let (from, to, pcm) = speaker_clip(state, &db, meeting, *speaker, *start)?;
            let text = store::segments(&db, meeting)?
                .iter()
                .find(|segment| segment["speaker"].as_i64() == Some(*speaker) && segment["startMs"].as_u64().is_some_and(|start| start <= from) && segment["endMs"].as_u64().is_some_and(|end| end >= to))
                .and_then(|segment| segment["text"].as_str().map(str::to_string));
            (pcm, text)
        }
        Source::Known(voice) => {
            let missing = |_| AppError::new("Pas d’extrait de cette voix : nommez de nouveau cette personne dans une réunion pour en garder un.");
            (files::read_voice_clip(&voice_clip_path(state, voice)?).map_err(missing)?, None)
        }
    };
    let live = alfred::now();
    if live.is_some() {
        pcm.truncate((LIVE_MS * SAMPLE_RATE / 1_000) as usize * 2);
    }
    let samples: Vec<f32> = pcm.chunks_exact(2).map(|pair| f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32_768.0).collect();
    let duration = samples.len() as u64 * 1_000 / SAMPLE_RATE;
    if let (Some((meeting, at)), Some(text)) = (live, &text) {
        let mut heard = lock(&HEARD);
        heard.retain(|(known, ..)| *known == meeting);
        heard.push((meeting, at, at + duration + LATE_MS, words(text)));
    }
    let stop = Arc::new(AtomicBool::new(false));
    if let Some(before) = lock(&PLAYING).replace(stop.clone()) {
        before.store(true, Ordering::SeqCst);
    }
    let what = match &source {
        Source::Speaker { meeting, speaker, .. } => json!({ "id": meeting, "speaker": speaker }),
        Source::Known(voice) => json!({ "voice": voice }),
    };
    let mut started = what.clone();
    started["playing"] = json!(true);
    started["durationMs"] = json!(duration);
    started["text"] = json!(text);
    state.emit(EVENT, started.clone());
    let state = state.clone();
    std::thread::spawn(move || {
        let played = sound(&state, &samples, &stop);
        {
            let mut playing = lock(&PLAYING);
            if playing.as_ref().is_some_and(|current| Arc::ptr_eq(current, &stop)) {
                *playing = None;
            }
        }
        let mut ended = what;
        ended["playing"] = json!(false);
        if let Err(error) = played {
            log::warn!("Extrait de voix non joué : {error}");
            ended["error"] = json!(error);
        }
        state.emit(EVENT, ended);
    });
    Ok(started)
}

/// Coupe l’extrait qui joue.
pub fn stop() -> bool {
    let playing = lock(&PLAYING).take();
    if let Some(stop) = &playing {
        stop.store(true, Ordering::SeqCst);
    }
    playing.is_some()
}

fn sound(state: &AppState, samples: &[f32], stop: &AtomicBool) -> Result<(), String> {
    if !cfg!(test) {
        return state.port::<dyn Speech>().play_clip(samples, SAMPLE_RATE as u32, stop);
    }
    // Aucun essai ne se fait entendre.
    let asked = std::time::Instant::now();
    while !stop.load(Ordering::SeqCst) && asked.elapsed() < std::time::Duration::from_millis(300) {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    Ok(())
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_string).collect()
}

/// Ce passage ne fait-il que répéter un extrait réécouté à ce moment ? Un mot de plus que l’extrait sur cinq, et il reste.
pub fn repeats(meeting: &str, start: u64, end: u64, text: &str) -> bool {
    let said = words(text);
    !said.is_empty()
        && lock(&HEARD).iter().any(|(known, from, to, replayed)| {
            let shared = end.min(*to).saturating_sub(start.max(*from));
            let common = said.iter().filter(|word| replayed.contains(word)).count();
            known == meeting && shared * 10 >= end.saturating_sub(start) * 8 && common * 5 >= said.len() * 4
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// L’extrait réécouté pendant la réunion ne s’écrit pas deux fois ; ce que les autres disent en même temps, si.
    #[test]
    fn a_replayed_sample_is_not_transcribed_again() {
        lock(&HEARD).push(("replay-1".into(), 60_000, 65_500, words("On garde le budget de mars, c’est validé.")));
        assert!(repeats("replay-1", 60_400, 64_000, "on garde le budget de mars"));
        assert!(!repeats("replay-1", 60_400, 64_000, "Non, attends, Paul doit encore signer le contrat"));
        assert!(!repeats("replay-1", 20_000, 24_000, "on garde le budget de mars"), "dit plus tôt : c’est la vraie phrase");
        assert!(!repeats("replay-1", 63_000, 80_000, "on garde le budget de mars"), "surtout après l’extrait");
        assert!(!repeats("replay-2", 60_400, 64_000, "on garde le budget de mars"));
    }
}
