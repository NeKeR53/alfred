//! Arrêter une tâche, et ce qui dépend d’elle.

use super::status::{STATUSES, STOPPED_BY_COORDINATOR, WORKING, ENDED_WITH_DELEGATE};
use super::actions::Action;
use crate::agents::adapters::delegation_store::{actions_of, set_actions};
use crate::kernel::error::AppResult;
use crate::kernel::Base;
use crate::agents::adapters::delegation_store as store;

/// Arrête les tâches d’un passage de `coordinator` qui travaillent encore, et clôt ce passage.
pub(super) fn end_passage_tasks(db: &Base, coordinator: &str, reason: &str) -> AppResult<usize> {
    let ids = store::passage_tasks(db, coordinator)?;
    let mut stopped = 0;
    for id in &ids {
        if stop_one(db, coordinator, id)?.is_some() {
            store::set_summary(db, id, reason)?;
            stopped += 1;
        }
    }
    store::close_passage(db, coordinator)?;
    Ok(stopped)
}

/// Les tâches en attente d’une coordinatrice : prêtes quand toutes leurs dépendances ont réussi, annulées dès que
/// l’une a fini sans succès. Rend les clés des tâches annulées.
pub(super) fn settle_dependents(db: &Base, coordinator: &str) -> AppResult<Vec<String>> {
    let mut cancelled = Vec::new();
    let waiting = store::waiting_tasks(db, coordinator)?;
    let mut cascade = true;
    while cascade {
        cascade = false;
        for (task, depends, key) in &waiting {
            if store::status_of(db, task)? != "waiting" {
                continue;
            }
            // Des dépendances illisibles ne valent pas « aucune » : la tâche partirait avant celles qu’elle attend.
            let depends: Vec<String> = serde_json::from_str(depends)?;
            let statuses: Vec<String> = depends.iter().map(|dependency| store::status_of(db, dependency)).collect::<AppResult<_>>()?;
            if statuses.iter().all(|status| status == "success") {
                store::mark_ready(db, task)?;
            } else if statuses.iter().any(|status| STATUSES.contains(&status.as_str()) && status != "success") {
                store::cancel_dependent(db, task, "Annulée : une tâche dont elle dépend n’a pas réussi.")?;
                cancelled.push(key.clone());
                cascade = true;
            }
        }
    }
    Ok(cancelled)
}

/// Arrête la tâche d’un délégué qui travaille ou attend de partir : elle passe « annulée » (« Arrêtée par la
/// coordinatrice »), ses dépendants sont annulés comme après un échec, et son tour est interrompu. Le rapport de ce
/// tour annulé est ignoré (`report`) : la coordinatrice n’est pas relancée. Rend `false` si la tâche ne travaillait
/// pas (`None`), sinon les clés des dépendants annulés.
pub(super) fn stop_one(db: &Base, coordinator: &str, id: &str) -> AppResult<Option<Vec<String>>> {
    let (status, conversation, thread) = store::stoppable(db, coordinator, id)?;
    if !WORKING.contains(&status.as_str()) {
        return Ok(None);
    }
    store::cancel_task(db, coordinator, id, STOPPED_BY_COORDINATOR)?;
    // Ses précisions en attente n’ont plus d’objet ; son tour en cours s’arrête.
    let mut actions: Vec<Action> = actions_of(db, id)?.into_iter().filter(|action| action.kind != "message").collect();
    if (status == "running" || (thread && status == "interrupted")) && conversation.is_some() {
        actions.push(Action { kind: "stop".into(), text: None });
    }
    set_actions(db, id, &actions)?;
    // Un délégué arrêté emporte ce qu’il a confié.
    if let (false, Some(conversation)) = (thread, &conversation) {
        end_passage_tasks(db, conversation, ENDED_WITH_DELEGATE)?;
    }
    Ok(Some(settle_dependents(db, coordinator)?))
}
