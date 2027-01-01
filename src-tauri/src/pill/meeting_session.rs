//! La réponse en réunion en cours, ou son absence.





use super::meeting_view::Decision;
use std::sync::{Mutex};


use tokio::sync::{mpsc, watch};





pub(super) struct Running {
    pub(super) stop: watch::Sender<bool>,
    pub(super) decisions: mpsc::UnboundedSender<Decision>,
}

pub(super) fn running() -> std::sync::MutexGuard<'static, Option<Running>> {
    static RUNNING: Mutex<Option<Running>> = Mutex::new(None);
    RUNNING.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Le parcours est-il en cours ?
pub fn active() -> bool {
    running().is_some()
}
