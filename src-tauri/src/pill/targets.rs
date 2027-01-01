//! Où mène ce qu’on ouvre depuis la pastille.

pub use crate::kernel::contracts::user::AGENT_TARGET;





use serde_json::Value;
use super::{tell};
use serde_json::json;




#[cfg(not(test))]




/// Destination d’un compte rendu : une page d’Alfred.
pub const PAGE_TARGET: &str = "page:";

/// Destination d’une nouvelle : une réunion, en grand dans la pastille.
pub const MEETING_TARGET: &str = "meeting:";

/// Événement : une nouvelle dite par la pastille, à garder dans la cloche de l’app, sans surimpression.
pub const TOLD_EVENT: &str = "pill:told";

/// Ce que la fenêtre principale ouvre : une conversation, ou le fil d’un agent.
pub(super) fn open_target(target: &str) -> Value {
    if let Some(page) = target.strip_prefix(tell::PAGE_TARGET) {
        return json!({ "page": page });
    }
    match target.strip_prefix(tell::AGENT_TARGET) {
        Some(agent) => json!({ "agent": agent }),
        None => json!({ "conversation": target }),
    }
}
