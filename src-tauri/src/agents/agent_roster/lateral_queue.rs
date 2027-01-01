//! La file des messages entre agents.

use serde_json::json;

use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;
use crate::agents::adapters::agent_roster_store::lateral_db;
use crate::agents::adapters::agent_roster_store as store;

/// Ce que la coquille écoute pour déposer les messages entre agents.
pub(super) const LATERAL_EVENT: &str = "agent:lateral";

/// Met un message dans la file des échanges, que la coquille dépose (`claim_lateral`). `kind` : `question`,
/// `information`, ou `mission` (demande de mission pour Alfred, `agent_missions.rs`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn queue_lateral(
    state: &AppState,
    id: &str,
    from: &str,
    from_conversation: &str,
    to: &str,
    kind: &str,
    text: &str,
    reply_to: Option<&str>,
) -> AppResult<()> {
    let space = state.space()?;
    store::insert_pending(&lateral_db(&space)?, id, from, from_conversation, to, kind, text, reply_to, crate::kernel::clock::now_millis())?;
    state.emit(LATERAL_EVENT, json!({ "id": id }));
    Ok(())
}
