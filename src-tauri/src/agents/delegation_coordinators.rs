//! Qui coordonne : marquer une coordinatrice, et dire de qui une conversation est le délégué.

use super::*;
use crate::agents::adapters::delegation_files as files;

/// Modes d’un délégué : ceux des agents de page.
pub(super) fn valid_mode(mode: &str) -> bool {
    matches!(mode, "complet" | "espace-de-travail")
}

/// Marque (ou démarque) une conversation coordinatrice. `cwd` est son dossier de travail : les dossiers des tâches
/// en sont des sous-dossiers, sauf dossier accordé au module. `max_mode` borne le mode de ses délégués.
pub fn set_coordinator(state: &AppState, conversation: &str, on: bool, cwd: &str, max_mode: &str) -> AppResult<()> {
    record_coordinator(state, conversation, on, cwd, max_mode, true)
}

pub(super) fn record_coordinator(state: &AppState, conversation: &str, on: bool, cwd: &str, max_mode: &str, marked: bool) -> AppResult<()> {
    let db = open(&state.space()?)?;
    if !on {
        store::forget_coordinator(&db, conversation)?;
        return Ok(());
    }
    if !valid_mode(max_mode) {
        return Err(AppError::new("Mode inconnu."));
    }
    if !files::is_folder(Path::new(cwd)) {
        return Err(AppError::new("Le dossier de la coordinatrice est introuvable."));
    }
    store::save_coordinator(&db, conversation, cwd, max_mode, marked)?;
    Ok(())
}

/// La conversation reçoit-elle les outils de délégation ? Oui, sauf une page que son module n’a pas lancée coordinatrice.
/// Un délégué et un passage d’automatisation délèguent aussi.
pub fn may_delegate(state: &AppState, conversation: &str) -> bool {
    if is_coordinator(state, conversation) {
        return true;
    }
    let scope = crate::kernel::conversation_scope::scope_of(state, conversation);
    (scope.is_none() || passage_of(scope.as_ref()).is_some()) && state.try_space().is_some()
}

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

/// Toute conversation ouverte par l’utilisateur devient coordinatrice à son premier `delegate`, sans qu’il la marque :
/// son dossier de travail, et des délégués dans son mode (« Ne jamais demander » : `complet`, sinon `espace-de-travail`).
pub(super) fn ensure_coordinator(state: &AppState, conversation: &str) -> AppResult<()> {
    if is_coordinator(state, conversation) {
        return Ok(());
    }
    let scope = crate::kernel::conversation_scope::scope_of(state, conversation);
    let passage = passage_of(scope.as_ref()).is_some();
    if scope.is_some() && !passage {
        return Err(AppError::new("Une conversation lancée par une page ne répartit le travail que si la page l’a lancée avec `coordinator: true`."));
    }
    let space = state.space()?;
    let cwd = crate::agents::session::cwd_of(state, conversation).unwrap_or_else(|| space.root.to_string_lossy().to_string());
    // Ses délégués prennent son mode, passage compris (AP-68 ; plafond du passage retiré le 2026-12-22).
    let max_mode = if crate::agents::consents::full(state, conversation) { "complet" } else { "espace-de-travail" };
    record_coordinator(state, conversation, true, &cwd, max_mode, false)?;
    state.emit("agent:coordinator", json!({ "conversation": conversation, "maxMode": max_mode }));
    Ok(())
}

pub fn is_coordinator(state: &AppState, conversation: &str) -> bool {
    state.try_space().and_then(|space| open(&space).ok()).is_some_and(|db| store::is_coordinator(&db, conversation))
}
