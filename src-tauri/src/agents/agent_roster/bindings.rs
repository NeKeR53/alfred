//! L’agent d’une conversation : le lire, l’attribuer.

use super::card::{lock_db, usable};
use crate::agents::api::ALFRED;
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;
use crate::agents::adapters::agent_roster_store as store;

/// Agent d’une conversation : celui que la coquille a rattaché, Alfred sinon.
pub fn agent_of(state: &AppState, conversation: &str) -> String {
    let read = || -> AppResult<Option<String>> {
        store::bound_agent(&*lock_db(state)?, conversation)
    };
    match read() {
        Ok(agent) => agent.unwrap_or_else(|| ALFRED.to_string()),
        // Une panne n’est pas une absence : un agent ne prend pas les droits d’Alfred parce que la base n’a pas répondu.
        Err(error) => {
            log::error!("agent de la conversation {conversation} illisible : {}", error.message);
            UNREADABLE.to_string()
        }
    }
}

/// Agent d’une conversation dont le lien n’a pas pu se lire : aucun agent n’a cet identifiant, il n’a donc aucun droit.
pub(super) const UNREADABLE: &str = "?";

/// Attribue une conversation à un agent, sans espace ouvert : les essais de parcours commencent là.
pub(crate) fn assign(state: &AppState, conversation: &str, agent: &str) -> AppResult<()> {
    store::bind(&*lock_db(state)?, conversation, agent)
}

/// Rattache le délégué d’une tâche à l’agent qui la mène (AP-22), par le cœur et avant sa première session : sa fiche
/// le borne (skills, dossiers, autorisations) sans attendre la coquille. Une fiche qui ne peut pas travailler
/// refuse le délégué, qui ne part jamais sans elle.
pub fn bind_delegate(state: &AppState, conversation: &str, agent: &str) -> AppResult<()> {
    usable(state, agent)?;
    store::bind(&*lock_db(state)?, conversation, agent)?;
    Ok(())
}

/// Pour les tests des autres domaines : `conversation` est tenue par `agent`.
#[cfg(test)]
pub fn bind_for_test(state: &AppState, conversation: &str, agent: &str) {
    store::bind_once(&lock_db(state).unwrap(), conversation, agent).unwrap();
}

/// Cette conversation est-elle celle où Alfred parle à l’utilisateur (AP-45) ? Il y reste disponible. Ni celle d’un
/// worker qu’il a lancé, ni une conversation tenue à un module, une page ou un passage d’automatisation.
pub fn hands_off(state: &AppState, conversation: &str) -> bool {
    agent_of(state, conversation) == ALFRED
        && crate::kernel::conversation_scope::scope_of(state, conversation).is_none()
        && !crate::agents::delegation::is_delegate_conversation(state, conversation)
}
