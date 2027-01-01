//! La conversation OpenCode que se partagent le pilote et la lecture du serveur.

use std::sync::atomic::AtomicBool;
use std::sync::Mutex as StdMutex;

use tokio::sync::{watch, Mutex};

use super::generated::types;
use super::pool;
use super::protocol::typed;
use super::state::State;
use crate::agents::event::HarnessEvent;
use crate::agents::session::{Autonomy, Sink, StartOptions};
use crate::kernel::error::AppResult;

pub struct OpenCode {
    pub(super) server: pool::Lease,
    pub(super) id: String,
    pub(super) cwd: String,
    /// Environnement des commandes de la conversation, donné aussi à chacun de ses sous-agents.
    pub(super) environment: types::SessionEnvironmentBody,
    pub(super) sink: Sink,
    pub(super) autonomy: Autonomy,
    pub(super) conversation: Option<String>,
    pub(super) limits: crate::agents::unattended::Limits,
    /// Réglages de la session. `agent_folders` suit la fiche : un dossier ajouté pendant le tour sert tout de suite.
    pub(super) options: StdMutex<StartOptions>,
    /// La session a la CLI `alfred`.
    pub(super) tools: bool,
    /// Le cœur voit chaque commande.
    pub(super) one_shot: bool,
    pub(super) running: watch::Sender<bool>,
    pub(super) send_lock: Mutex<()>,
    pub(super) state: StdMutex<State>,
    pub(super) stopped: AtomicBool,
}

impl OpenCode {
    pub(super) fn emit(&self, event: HarnessEvent) {
        self.sink.emit(event);
    }

    pub(super) fn opencode_id(&self) -> AppResult<types::SessionId> {
        typed(&self.id)
    }

    pub(super) fn owns(&self, session: &str) -> bool {
        session == self.id || self.state.lock().is_ok_and(|state| state.tasks.owns(session))
    }
}
