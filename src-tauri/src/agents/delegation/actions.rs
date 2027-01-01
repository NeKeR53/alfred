//! Les actions de la coordinatrice sur un délégué, gardées dans sa tâche.

use serde::{Deserialize, Serialize};

use crate::agents::adapters::delegation_store::{actions_of, set_actions};
use crate::kernel::error::AppResult;
use crate::kernel::Base;

/// Action de la coordinatrice sur un délégué, gardée dans sa tâche jusqu’à ce qu’une interface l’exécute :
/// `message` (précision à déposer dans sa conversation), `stop` (arrêter son tour), `archive` (archiver sa
/// conversation).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub(in crate::agents) struct Action {
    pub(in crate::agents) kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::agents) text: Option<String>,
}

pub(super) fn push_action(db: &Base, id: &str, action: Action) -> AppResult<()> {
    let mut actions = actions_of(db, id)?;
    actions.push(action);
    set_actions(db, id, &actions)
}
