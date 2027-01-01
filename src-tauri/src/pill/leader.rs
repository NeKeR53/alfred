//! Qui mène une conversation : Alfred, un agent ou un worker.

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
