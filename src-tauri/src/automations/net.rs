//! Le filet des passages (AP-185, `docs/automatisations.md`) : un passage qui n’avance plus se voit et se libère seul.
//!
//! Chaque passage porte une échéance, comptée en temps d’éveil (`awake.rs`), reculée à chaque chose qu’il entreprend,
//! toujours au-delà de la limite que cette chose a déjà. La boucle des plannings la contrôle de l’extérieur, sans
//! toucher à la pastille : un fil arrêté sur un verrou ne se coupe pas, sa place se rend quand même.

use crate::kernel::error::AppError;
use crate::kernel::state::AppState;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use super::adapters::store::{lock_db, record_run, set_running_outcome};
use super::definition::existing;
use super::journal::log_line;
use super::slot::{Passage, STOP_EVENT, is_running, running};
use super::stuck::stuck;
use super::trace::Trace;
use super::reports;
use super::supervision;
use std::sync::atomic::Ordering;

/// Libère chaque passage dont l’échéance est passée (`now` : temps d’éveil), et remplace les écoutes qui ne répondent
/// plus. Rend les fils qui écrivent la suite : la boucle des plannings ne les attend pas.
pub(super) fn reap(state: &Arc<AppState>, now: Duration) -> Vec<std::thread::JoinHandle<()>> {
    reap_where(state, now, |_| true)
}

/// Comme [`reap`], pour les passages dont la clé est retenue (les essais partagent la table des passages).
pub(super) fn reap_where(state: &Arc<AppState>, now: Duration, mine: impl Fn(&str) -> bool) -> Vec<std::thread::JoinHandle<()>> {
    let activity = state.port::<dyn crate::kernel::contracts::user::Activity>();
    let dead: Vec<(String, Arc<Passage>, Duration)> = {
        let Ok(mut running) = running().lock() else { return Vec::new() };
        let late: Vec<String> = running.iter().filter(|(key, passage)| mine(key) && passage.due() <= now).map(|(key, _)| key.clone()).collect();
        late.into_iter()
            .filter_map(|key| {
                let passage = running.get(&key)?.clone();
                passage.dead.store(true, Ordering::SeqCst);
                passage.stopped.store(true, Ordering::SeqCst);
                passage.halt.store(true, Ordering::SeqCst);
                passage.cut.notify_one();
                // Avant de rendre la place : le passage suivant fait sa propre nouvelle.
                activity.passage_ended(key.split('\u{0}').next_back().unwrap_or_default());
                running.remove(&key);
                let silent = now.saturating_sub(passage.beat());
                Some((key, passage, silent))
            })
            .collect()
    };
    state.listening.reap(state, now, &[]);
    dead.into_iter()
        .map(|(key, passage, silent)| {
            let state = state.clone();
            std::thread::spawn(move || bury(&state, &key, &passage, silent))
        })
        .collect()
}

/// Écrit la fin d’un passage libéré, prévient, et arrête ce qu’il avait ouvert. La pastille vient en dernier : c’est
/// elle qui peut ne pas répondre.
fn bury(state: &Arc<AppState>, key: &str, passage: &Arc<Passage>, silent: Duration) {
    let Some((space, id)) = key.split_once('\u{0}') else { return };
    let (id, supervising) = id.strip_suffix(":superviser").map_or((id, false), |id| (id, true));
    let minutes = silent.as_secs() / 60;
    let error = AppError::new(crate::kernel::i18n::fr(format!("Passage interrompu : il n’avançait plus depuis {minutes} min.")));
    log::warn!("automatisation {id} : passage libéré, sans progrès depuis {minutes} min");
    let conversation = passage.conversation.lock().ok().and_then(|known| known.clone());
    let automation = lock_db(state).and_then(|db| existing(&db, space, id)).ok();
    let opened = state.try_space().filter(|open| open.key() == space);
    let mut told = None;
    // Un suivant déjà parti garde son état.
    if !supervising && !is_running(space, id) {
        record_run(state, space, id, "error", Some(&error.message), None);
        if let Ok(db) = lock_db(state) {
            let _ = set_running_outcome(&db, space, id, "error");
        }
    }
    if let (Some(automation), Some(opened)) = (&automation, &opened) {
        let origin = automation.last_trigger.clone().unwrap_or_default();
        let trace = Trace::default();
        let result = Err(error.clone());
        let report = (!supervising)
            .then(|| reports::report(state, opened, automation, &origin, &result, &trace, conversation.as_deref(), None))
            .flatten();
        let mut detail = json!({ "trigger": origin, "error": error.message });
        if let Some(conversation) = &conversation {
            detail["conversation"] = json!(conversation);
        }
        if let Some(report) = &report {
            detail["report"] = json!(report.id);
        }
        let summary = format!("{origin} → {}", automation.action.label());
        log_line(state, "automation", id, false, None, &summary, Some(&detail));
        if !supervising {
            told = stuck(state, space, automation, &passage.since, report.as_ref().map(|report| report.id));
            if let Some(report) = report {
                supervision::after_death(state, automation, report, &error);
            }
        }
    }
    // Son écoute, s’il en avait une : remplacée une fois l’échec écrit, pour que la neuve sache qu’il y a une panne.
    state.listening.reap(state, Duration::ZERO, std::slice::from_ref(passage));
    state.emit("automations:changed", Value::Null);
    if let Some(conversation) = &conversation {
        state.emit(STOP_EVENT, json!({ "automation": id, "conversation": conversation }));
        state.port::<dyn crate::agents::api::Delegations>().passage_ended(state, conversation);
        state.port::<dyn crate::kernel::contracts::user::Activity>().turn_ended(state, conversation);
    }
    state.port::<dyn crate::kernel::contracts::user::Attention>().withdraw(state, crate::kernel::contracts::user::Gone::Automation(id));
    if let Some(told) = told {
        told.tell(state);
    }
}

#[cfg(all(test, unix))]
#[path = "net_tests.rs"]
mod tests;
