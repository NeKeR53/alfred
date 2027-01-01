//! Apprendre la tête et la calibration d’une décision, en arrière-plan, une à la fois.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use super::memory::{kept_read, memory, memory_key, store};
use super::registry::{definition, start_key, starts};
use super::store::{self, Example, Kept, Report, Source, Trained};
use super::tete::head;
use super::{actions_choix, calibrate, journal, model, pastille_choix, teach, vega};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

/// Vrais exemples gardés pour apprendre : les plus récents. Ceux de départ s’y ajoutent.
const MAX_EXAMPLES: usize = 500;

/// Apprentissages demandés, par décision : un seul à la fois ; une demande pendant qu’il tourne le relance après.
fn fitting() -> std::sync::MutexGuard<'static, HashMap<String, bool>> {
    static FITTING: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();
    FITTING.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(super) fn schedule_fit(state: &AppState, id: &str) {
    // Les actions à la voix ne se réapprennent pas sur le poste : relire leurs milliers de phrases prendrait un quart
    // d’heure de calcul. Ses corrections se retiennent sans réapprendre (`actions::read`).
    if id == actions_choix::ID || id == actions_choix::VIDEO_ID {
        return;
    }
    // Le fil de fond tient l’état partagé d’Alfred ; les tests apprennent à la demande (`fit`).
    let Some(state) = AppState::running().filter(|shared| std::ptr::eq(shared.as_ref(), state)) else {
        return;
    };
    let Ok(key) = memory_key(&state, id) else { return };
    {
        let mut fitting = fitting();
        if let Some(again) = fitting.get_mut(&key) {
            *again = true;
            return;
        }
        fitting.insert(key.clone(), false);
    }
    let id = id.to_string();
    let failed_key = key.clone();
    let spawned = std::thread::Builder::new().name("learned-fit".into()).spawn(move || loop {
        if let Err(error) = fit(&state, &id) {
            log::warn!("Décision apprise {id} : apprentissage impossible : {}", error.message);
        }
        let mut fitting = fitting();
        if fitting.get(&key).copied() == Some(true) {
            fitting.insert(key.clone(), false);
            continue;
        }
        fitting.remove(&key);
        return;
    });
    if spawned.is_err() {
        fitting().remove(&failed_key);
    }
}

/// Apprend la tête et la calibration d’une décision sur ses exemples. Lit (une fois) les demandes pas encore lues.
pub fn fit(state: &AppState, id: &str) -> AppResult<Report> {
    fit_drawn(state, id, 0)
}

/// Le rang d’un exemple : tiré de ses mots, jamais de l’ordre où il est arrivé.
fn rank(example: &Example, draw: u8) -> Vec<u8> {
    use sha2::Digest;
    let mut hasher = sha2::Sha256::new();
    hasher.update([draw]);
    hasher.update(store::normal(&example.text));
    hasher.finalize().to_vec()
}

/// `draw` : un autre ordre des mêmes exemples, pour mesurer ce que l’ordre change (`tests_golden.rs`).
pub(super) fn fit_drawn(state: &AppState, id: &str, draw: u8) -> AppResult<Report> {
    let started = Instant::now();
    let definition = definition(state, id)?;
    let labels = definition.labels();
    let asked = definition.asked();
    let store = store(state, id)?;
    // Les exemples de départ d’abord : un vrai exemple de même texte les remplace.
    let starts = starts(state, id)?;
    let all = store::current(&[starts.clone(), store.examples()?].concat());
    let (active, set_aside): (Vec<Example>, Vec<Example>) = all.into_iter().partition(|example| labels.contains(&example.label));
    // Les exemples de départ restent : ils couvrent chaque choix. Parmi les vrais, les plus récents.
    let mut dropped = active.iter().filter(|example| example.source != Source::Depart).count().saturating_sub(MAX_EXAMPLES);
    let mut active: Vec<Example> = active
        .into_iter()
        .filter(|example| {
            let drops = dropped > 0 && example.source != Source::Depart;
            dropped -= usize::from(drops);
            !drops
        })
        .collect();
    active.sort_by_cached_key(|example| rank(example, draw));
    let min_examples = calibrate::min_rows(labels.len());
    let mut report = Report {
        examples: active.len(),
        set_aside: set_aside.len(),
        start: active.iter().filter(|example| example.source == Source::Depart).count(),
        start_key: start_key(&starts),
        min_examples,
        at: crate::kernel::clock::now_millis(),
        ..Default::default()
    };
    let mut reads: HashMap<String, Kept> = HashMap::new();
    let mut x: Vec<Vec<f32>> = Vec::new();
    let mut y: Vec<usize> = Vec::new();
    let mut weights: Vec<f32> = Vec::new();
    let mut engine_guess: Vec<usize> = Vec::new();
    for example in &active {
        let key = store::read_key(&asked, &example.text);
        let kept = match kept_read(state, id, &key)? {
            Some(kept) => kept,
            None => {
                let read = model::read(state, &example.text, &asked.question())?;
                Kept { features: read.features, engine: read.engine }
            }
        };
        x.push(kept.features.clone());
        y.push(labels.iter().position(|label| *label == example.label).unwrap_or(0));
        weights.push(example.weight);
        engine_guess.push(vega::argmax(&kept.engine.probs));
        reads.insert(key, kept);
    }
    let classes: HashSet<usize> = y.iter().copied().collect();
    let mut head = None;
    let mut calibration = None;
    if classes.len() >= 2 && active.len() >= 4 {
        if active.len() < min_examples {
            // Mode ombre : une tête sur tous les exemples, qui prédit sans router.
            report.shadow = true;
            report.fit_rows = active.len();
            head = Some(head::Head::fit(&labels, &x, &y, &weights).map_err(AppError::new)?);
        } else {
            let taught = teach::teach(&labels, &x, &y, &weights, labels.iter().position(|label| label == definition.rest)).map_err(AppError::new)?;
            let engine_accuracy = engine_guess.iter().zip(&y).filter(|(guess, label)| guess == label).count() as f64 / y.len() as f64;
            let chance = 1.0 / labels.len() as f64;
            report.fit_rows = active.len();
            report.calibration_rows = taught.judged;
            report.cv = taught.accuracy;
            report.engine_accuracy = Some(engine_accuracy);
            report.served = taught.accuracy.is_some_and(|accuracy| accuracy > chance.max(engine_accuracy));
            calibration = taught.calibration;
            head = Some(taught.head);
        }
    }
    report.ms = started.elapsed().as_millis() as u64;
    let has_head = head.is_some();
    let trained = Trained { asked, head, calibration, report: report.clone() };
    store.save_trained(&trained)?;
    store.save_reads(&reads)?;
    let key = memory_key(state, id)?;
    let mut memory = memory();
    let loaded = memory.entry(key).or_default();
    loaded.trained = Some(Some(Arc::new(trained)));
    loaded.reads = Some(reads);
    drop(memory);
    if id == pastille_choix::ID && has_head {
        let taken = active.iter().map(|example| (store::normal(&example.text), example.label.clone())).collect();
        journal::learned(state, &taken, &report);
    }
    log::info!(
        "Décision apprise {id} : {} exemples ({} écartés), {}, validation croisée {}, moteur seul {}, en {} ms",
        report.examples,
        report.set_aside,
        if report.shadow { "mode ombre".to_string() } else if report.served { "tête servie".to_string() } else { "tête non servie".to_string() },
        report.cv.map_or("—".into(), |cv| format!("{:.0} %", cv * 100.0)),
        report.engine_accuracy.map_or("—".into(), |accuracy| format!("{:.0} %", accuracy * 100.0)),
        report.ms
    );
    Ok(report)
}
