//! De qui une conversation est le délégué, et qui coordonne : lecture seule.

use std::collections::HashSet;

use crate::agents::adapters::delegation_store::{is_delegate, open};
use crate::kernel::app_db::AgentScope;
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;
use crate::agents::adapters::delegation_store as store;

/// Automatisation dont un passage tient la conversation de ce périmètre (`automatisation:<id>`, suivi d’un suffixe
/// pour une revue).
pub(super) fn passage_of(scope: Option<&AgentScope>) -> Option<String> {
    let rest = scope?.module.strip_prefix("automatisation:")?;
    Some(rest.split(':').next().unwrap_or(rest).to_owned()).filter(|id| !id.is_empty())
}

/// La conversation est-elle la tâche déléguée d’une autre ? (`false` sans espace.)
pub fn is_delegate_conversation(state: &AppState, conversation: &str) -> bool {
    state.try_space().and_then(|space| open(&space).ok()).is_some_and(|db| is_delegate(&db, conversation).unwrap_or(false))
}

/// Conversations des délégués de l’espace, sauf les fils d’agents et les tâches portées par un module.
pub fn delegate_conversations(state: &AppState) -> AppResult<Vec<String>> {
    store::delegate_conversations(&open(&state.space()?)?)
}

/// Tâche que mène cette conversation de délégué (pas le fil d’un agent).
pub(super) fn task_of(state: &AppState, conversation: &str) -> Option<String> {
    store::delegate_task(&open(&state.try_space()?).ok()?, conversation).ok().flatten()
}

/// Conversation à qui parle un délégué : la coordinatrice en haut de la chaîne, que l’utilisateur lit.
pub fn root_coordinator(state: &AppState, conversation: &str) -> Option<String> {
    let mut current = conversation.to_owned();
    let mut seen = HashSet::new();
    while is_delegate_conversation(state, &current) && seen.insert(current.clone()) {
        current = coordinator_of(state, &current)?;
    }
    (current != conversation).then_some(current)
}

/// Coordinatrice qui a confié sa tâche à cette conversation ; pour le fil d’un agent, seulement tant que la mission
/// travaille.
pub fn coordinator_of(state: &AppState, conversation: &str) -> Option<String> {
    store::coordinator_of(&open(&state.try_space()?).ok()?, conversation).ok().flatten()
}

/// Pour les tests des autres domaines : la tâche `id` a été confiée pendant `turn`.
#[cfg(test)]
pub fn test_asked_in(state: &AppState, id: &str, turn: &str) {
    open(&state.space().unwrap()).unwrap().execute("UPDATE _alfred_agent_tasks SET asked_in = ?2 WHERE id = ?1", [id, turn]).unwrap();
}

/// Pour les tests des autres domaines : `conversation` mène une tâche de `coordinator`.
#[cfg(test)]
pub fn test_entrust(state: &AppState, coordinator: &str, conversation: &str) {
    open(&state.space().unwrap())
        .unwrap()
        .execute(
            "INSERT INTO _alfred_agent_tasks (id, coordinator, key, goal, cwd, mode, depends, status, conversation, position, created_at, updated_at)
             VALUES (?2, ?1, 'page', 'Une page', '', 'espace-de-travail', '[]', 'running', ?2, 0, 0, 0)",
            [coordinator, conversation],
        )
        .unwrap();
}

/// Conversation lancée par une page ou tâche déléguée : personne n’y répond, sauf si l’utilisateur y écrit.
pub fn runs_for_another(state: &AppState, conversation: &str) -> bool {
    crate::kernel::conversation_scope::scope_of(state, conversation).is_some()
        || state.try_space().and_then(|space| open(&space).ok()).is_some_and(|db| is_delegate(&db, conversation).unwrap_or(false))
}

pub fn is_coordinator(state: &AppState, conversation: &str) -> bool {
    state.try_space().and_then(|space| open(&space).ok()).is_some_and(|db| store::is_coordinator(&db, conversation))
}
