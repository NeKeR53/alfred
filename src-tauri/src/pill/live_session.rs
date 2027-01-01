//! La conversation vocale en cours : son monde, son registre, ses réglages lus.

use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{json, Value};
use tokio::time::Instant;

use super::effect::Run;
use super::live::{Conversation, Settings, IDLE_CHOSEN, SETTING};
use crate::kernel::state::AppState;

/// Le monde réel : Laya, les voix gardées, la pastille.
pub struct Alfred {
    pub(super) state: Arc<AppState>,
    /// Les effets d’une demande (`effects.rs`).
    pub(super) run: Run,
    pub(super) meeting: OnceLock<String>,
    /// Les demandes faites tout de suite à l’écran.
    pub(super) acted: Mutex<Vec<u64>>,
}

pub(super) struct Running {
    pub(super) state: Arc<AppState>,
    pub(super) conversation: Arc<Conversation<Alfred>>,
    pub(super) started: Instant,
    /// Les phrases à dire, une à une.
    pub(super) voice: tokio::sync::mpsc::UnboundedSender<String>,
}

pub(super) fn running() -> std::sync::MutexGuard<'static, Option<Running>> {
    static RUNNING: Mutex<Option<Running>> = Mutex::new(None);
    RUNNING.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Une conversation est-elle en cours ?
pub fn active() -> bool {
    running().is_some()
}

pub fn load(state: &AppState) -> Settings {
    let stored = state.app_db.lock().ok().and_then(|db| crate::kernel::app_db::get_setting(&db, SETTING).ok().flatten());
    settings_of(stored)
}

/// Un délai d’arrêt ne vaut que s’il a été choisi : les réglages d’avant gardaient l’ancien défaut (30 s) avec les autres.
pub(super) fn settings_of(stored: Option<Value>) -> Settings {
    let chosen = stored.as_ref().is_some_and(|value| value[IDLE_CHOSEN] == json!(true));
    let mut settings = stored.and_then(|value| serde_json::from_value::<Settings>(value).ok()).unwrap_or_default();
    if !chosen {
        settings.idle_seconds = 0;
    }
    settings.clamped()
}
