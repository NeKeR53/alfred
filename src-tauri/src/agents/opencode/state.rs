//! L’état d’une conversation OpenCode : sa lecture du direct, ses accords et ses sous-agents.

use std::collections::HashMap;

use super::mapping::LiveMapper;
use super::tasks;

#[derive(Default)]
pub(super) struct State {
    pub(super) mapper: LiveMapper,
    pub(super) last_seq: Option<i64>,
    /// Message de l’utilisateur de la demande en cours : point de départ d’un rattrapage.
    pub(super) user_message_id: Option<String>,
    /// Un trou s’est vu avant que la demande en cours ait son message : le rattrapage attend de le connaître.
    pub(super) missed: bool,
    /// Demandes d’accord en attente, et la session qui les pose (la conversation ou un sous-agent).
    pub(super) permissions: HashMap<String, String>,
    pub(super) tasks: tasks::Tasks,
}
