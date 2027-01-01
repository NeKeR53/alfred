//! Décider : lire un texte avec la tête d’une décision, sans retenir la pastille.

use std::sync::Arc;
use std::time::Instant;

use serde_json::{json, Value};

use super::decided::{Decided, Reading, Waited, Weighable, MAX_TEXT, WAIT};
use super::fit::schedule_fit;
use super::measures::measure;
use super::memory::{keep_read, kept_read, memory_key, predictions, store, trained, Predicted};
use super::model::Asked;
use super::registry::{definition, start_key, starts};
use super::store::{self, Kept, Trained};
use super::tete::head;
use super::{adresse_choix, calibrate, gestes_choix, model, pastille_choix, teach};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

fn probabilities(labels: &[String], probs: &[f64]) -> serde_json::Map<String, Value> {
    labels.iter().zip(probs).map(|(label, p)| (label.clone(), json!((p * 1e4).round() / 1e4))).collect()
}

/// La tête manque, ou a appris une autre question, d’autres choix ou d’autres exemples de départ.
fn outdated(state: &AppState, id: &str, trained: Option<&Trained>, current: &Asked) -> bool {
    trained.is_none_or(|trained| trained.asked != *current || starts(state, id).is_ok_and(|starts| trained.report.start_key != start_key(&starts)))
}

/// Apprend en arrière-plan ce qui manque à une décision, avant qu’on en ait besoin.
pub fn refresh(state: &AppState, id: &str) -> AppResult<()> {
    let current = definition(state, id)?.asked();
    if outdated(state, id, trained(state, id)?.as_deref(), &current) {
        schedule_fit(state, id);
    }
    Ok(())
}

/// Apprend en arrière-plan ce qui manque à chaque décision. Sans effet quand tout est à jour.
pub fn refresh_all(state: &Arc<AppState>) {
    if cfg!(test) || model::installed(state).is_none() {
        return;
    }
    let state = state.clone();
    crate::kernel::blocking::spawn(async move {
        let _ = tokio::task::spawn_blocking(move || {
            for id in [pastille_choix::ID, gestes_choix::ID, adresse_choix::ID] {
                let _ = refresh(&state, id);
            }
        })
        .await;
    });
}

/// Décide `text`, sans retenir la pastille plus de [`WAIT`]. Un modèle qui dort se réveille sans être attendu ; s’il
/// démarrait déjà ([`ready`]), il est presque prêt et s’attend.
pub async fn decide_soon(state: &Arc<AppState>, id: &'static str, text: &str) -> Waited {
    if !cfg!(test) && model::installed(state).is_none() {
        return Waited::Missing;
    }
    let cold = !cfg!(test) && !model::warm();
    let asleep = cold && !model::loading();
    let (worker, owned) = (state.clone(), text.to_string());
    let mut reading: Reading = tokio::task::spawn_blocking(move || decide(&worker, id, &owned));
    if asleep {
        return Waited::Cold(reading);
    }
    match tokio::time::timeout(WAIT, &mut reading).await {
        Ok(Ok(Ok(decided))) => Waited::Decided(decided),
        Ok(Ok(Err(error))) => Waited::Failed(error),
        Ok(Err(_)) => Waited::Failed(AppError::new("lecture interrompue")),
        Err(_) if cold => Waited::Cold(reading),
        Err(_) => Waited::Slow(reading),
    }
}

/// Décide `text` avec la décision `id`. Bloquant (lecture par le processus du modèle) : jamais sur le fil de la
/// fenêtre ni dans le moteur asynchrone. Une décision absente ou un modèle manquant est une erreur claire, jamais un
/// choix inventé ; trop peu d’exemples ou des choix changés rendent `review`.
pub fn decide(state: &AppState, id: &str, text: &str) -> AppResult<Decided> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > MAX_TEXT {
        return Err(AppError::new(format!("Décision apprise : le texte est vide ou dépasse {MAX_TEXT} caractères.")));
    }
    let definition = definition(state, id)?;
    let labels = definition.labels();
    if labels.len() < 2 {
        return Err(AppError::new(format!("Décision apprise « {id} » : moins de deux choix, rien à décider.")));
    }
    let current = definition.asked();
    let trained = trained(state, id)?;
    // La tête décide avec la question exacte sur laquelle elle a appris, si les choix n’ont pas changé.
    let usable = trained.as_ref().filter(|trained| trained.asked.labels == labels);
    let asked = usable.map_or_else(|| current.clone(), |trained| trained.asked.clone());
    if outdated(state, id, trained.as_deref(), &current) {
        schedule_fit(state, id);
    }
    let key = store::read_key(&asked, text);
    let started = Instant::now();
    let kept = match kept_read(state, id, &key)? {
        Some(kept) => kept,
        None => {
            let read = model::read(state, text, &asked.question())?;
            let (kept, ms) = (Kept { features: read.features, engine: read.engine }, read.ms);
            if asked == current {
                // Gardée pour l’apprentissage : la même demande ne sera pas relue.
                keep_read(state, id, key, kept.clone())?;
            }
            let _ = measure(state, id, |measures| {
                measures.reads += 1;
                measures.read_ms += ms;
            });
            kept
        }
    };
    let examples = store(state, id)?.examples().map(|all| store::current(&all).len()).unwrap_or(0);
    let min_examples = calibrate::min_rows(labels.len());
    let mut weighable = None;
    let answer = match usable.and_then(|trained| trained.head.as_ref().map(|head| (trained, head))) {
        Some((trained, head)) => {
            let probs = head.predict(&kept.features).map_err(AppError::new)?;
            if trained.report.served && !trained.report.shadow {
                let mut answer = calibrate::route(probs, None, None, trained.calibration.as_ref());
                let near = head.neighbors(&kept.features).map_err(AppError::new)?;
                if let Some(line) = trained.calibration.as_ref().and_then(|calibration| calibration.line) {
                    weighable = Some(Weighable { labels: labels.clone(), probs: answer.probs.clone(), line, near: near.clone() });
                }
                // Une tête repliée (les actions à la voix) n’a pas de voisins à consulter : ses seuils sont les siens.
                if answer.auto && labels[answer.choice] != definition.rest && !head.near.is_empty() {
                    let near = near[answer.choice];
                    if near < teach::NEAR {
                        answer.auto = false;
                        answer.reason = format!("{} ; {near} des {} exemples les plus proches seulement sont de cet avis", answer.reason, head::NEIGHBORS);
                    }
                }
                answer
            } else {
                let mut answer = calibrate::route(probs, None, None, None);
                answer.auto = false;
                answer.reason = if trained.report.shadow {
                    format!("mode ombre : {} exemples sur {}", trained.report.examples, trained.report.min_examples)
                } else {
                    "la tête ne bat pas encore le moteur seul".into()
                };
                answer
            }
        }
        None => {
            let engine = &kept.engine;
            let mut answer = calibrate::route(engine.probs.clone(), engine.set.clone(), Some(engine.abstain), None);
            answer.auto = false;
            answer.reason = if trained.is_some() { "choix changés : la tête réapprend".into() } else { "aucun exemple appris".into() };
            answer
        }
    };
    let shadow = usable.is_none_or(|trained| trained.report.shadow);
    let decided = Decided {
        decision: id.to_string(),
        choice: labels[answer.choice].clone(),
        probabilities: probabilities(&labels, &answer.probs),
        confidence: (answer.confidence * 1e4).round() / 1e4,
        route: if answer.auto { "auto" } else { "review" },
        abstain: answer.abstain.unwrap_or(false),
        reason: answer.reason,
        examples,
        min_examples,
        shadow,
        served: usable.is_some_and(|trained| trained.head.is_some() && trained.calibration.is_some() && trained.report.served && !trained.report.shadow),
        ms: started.elapsed().as_millis() as u64,
        weighable,
    };
    predictions().insert(
        (memory_key(state, id)?, store::normal(text)),
        Predicted { choice: decided.choice.clone(), routed: false, shadow },
    );
    Ok(decided)
}
