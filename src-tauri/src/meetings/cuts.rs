//! Couper les passages dits par plusieurs voix : où couper, et la coupe aux mots.

use super::adapters::store;
use super::diarize::{self, Diarization, Turn};
use super::words;
use crate::kernel::error::{AppError, AppResult};
use crate::voice::api::Word;

/// Les passages à couper : `(numéro, piste, morceaux (début, fin) en ms)`.
pub(super) type SplitPlan = Vec<(i64, Option<usize>, Vec<(u64, u64)>)>;

/// Les pistes d’un passage : le son entier, le micro, le son du système.
pub(super) const TRACKS: [Option<usize>; 3] = [None, Some(diarize::MIC), Some(diarize::SYSTEM)];

/// Les passages à couper, du dernier au premier (une coupe renumérote ceux qui suivent).
pub(super) fn split_plan(db: &crate::kernel::Base, id: &str, diarization: &Diarization) -> AppResult<SplitPlan> {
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
pub(super) const HEARD_SLACK: f64 = 0.5;

/// La séparation a entendu tous les mots d’un passage : `heard`, la fin de son dernier tour (secondes).
pub(super) fn heard_all(words: &[Word], heard: f64) -> bool {
    words.last().is_some_and(|word| word.1 as f64 / 1000.0 <= heard + HEARD_SLACK)
}

pub(super) fn split_passage(db: &mut crate::kernel::Base, id: &str, idx: i64, parts: &[(u64, u64, String)]) -> AppResult<()> {
    store::split_segment(db, id, idx, parts)?.then_some(()).ok_or_else(|| AppError::new("Ce passage n’existe plus."))
}

/// Coupe aux mots les passages dits par plusieurs voix, du dernier au premier (une coupe renumérote ceux qui suivent).
/// Un passage pas entendu jusqu’au bout attend : une coupe ne se défait pas. Rend le nombre de passages coupés.
/// En direct, c’est la seule coupe ; à la fin, les morceaux retranscrits ne laissent que les répliques courtes.
pub(super) fn cut_at_words(db: &mut crate::kernel::Base, id: &str, turns: &[Vec<Turn>; 3], heard: f64, finished: bool) -> AppResult<usize> {
    let timed = store::segment_words(db, id)?;
    let mut cut = 0;
    for store::Span { idx, start, end, track } in store::segment_spans(db, id)?.into_iter().rev() {
        let Some(words) = timed.get(&idx).filter(|words| heard_all(words, heard)) else { continue };
        let parts = words::pieces(&turns[track.map_or(0, |t| t + 1)], words, start, end, finished);
        if !parts.is_empty() {
            split_passage(db, id, idx, &parts)?;
            cut += 1;
        }
    }
    Ok(cut)
}
