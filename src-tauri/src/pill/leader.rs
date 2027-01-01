//! Qui mène une conversation : Alfred, un agent ou un worker.

use crate::kernel::error::AppError;
use crate::kernel::error::AppResult;
use serde_json::json;
use super::{CONVERSATION_SETTING};
use super::targets;
use crate::kernel::state::AppState;

/// Celui qui mène cette conversation (identifiant, nom), si ce n’est pas Alfred : un agent, ou un worker (AP-64).
pub(super) fn other_leader(state: &AppState, conversation: &str) -> Option<(String, String)> {
    let agent = match conversation.strip_prefix(targets::AGENT_TARGET) {
        Some(agent) => agent.to_string(),
        None => state.port::<dyn crate::agents::api::Roster>().agent_of(state, conversation),
    };
    if agent != crate::agents::api::ALFRED {
        let name = state.port::<dyn crate::agents::api::Roster>().find(state, &agent).ok().flatten().map(|found| found.definition.name);
        return Some((agent.clone(), name.unwrap_or(agent)));
    }
    state.port::<dyn crate::agents::api::Delegations>().is_delegate(state, conversation)
        .then(|| (crate::agents::api::WORKER.to_string(), crate::kernel::i18n::tr("Worker")))
}

/// La réponse de cette conversation se lit-elle dans le fil d’Alfred (ni un autre agent, ni un délégué) ?
pub(crate) fn in_alfred_thread(state: &AppState, conversation: &str) -> bool {
    other_leader(state, conversation).is_none()
}

/// Conversation « Pastille » de l’agent Alfred : celle gardée, ou un identifiant neuf que la coquille créera.
pub(super) fn pill_conversation(state: &AppState) -> AppResult<String> {
    let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
    if let Some(id) = crate::kernel::app_db::get_setting(&db, CONVERSATION_SETTING)?.and_then(|value| value.as_str().map(str::to_string)) {
        return Ok(id);
    }
    let id = format!("pastille-{}", uuid::Uuid::new_v4().simple());
    crate::kernel::app_db::set_setting(&db, CONVERSATION_SETTING, &json!(id))?;
    Ok(id)
}
