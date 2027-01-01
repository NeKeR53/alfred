//! La conversation Claude Code que se partagent le pilote et la lecture du CLI : son état, et ce qu’on lui écrit.

use std::sync::Mutex;

use serde_json::{json, Value};

use super::state::State;
use super::translation::exact_model;
use crate::agents::adapters::process::LineProcess;
use crate::agents::event::HarnessEvent;
use crate::agents::program::unavailable;
use crate::agents::session::{Autonomy, Sink};
use crate::kernel::error::AppResult;

pub(super) struct Inner {
    pub(super) sink: Sink,
    pub(super) autonomy: Autonomy,
    pub(super) one_shot: bool,
    pub(super) granted: crate::agents::harness_commands::Granted,
    pub(super) conversation: Option<String>,
    pub(super) limits: crate::agents::unattended::Limits,
    pub(super) own: crate::agents::own_folders::OwnFolders,
    pub(super) cwd: String,
    pub(super) state: Mutex<State>,
    pub(super) process: Mutex<Option<std::sync::Weak<LineProcess>>>,
}

impl Inner {
    pub(super) fn emit(&self, event: HarnessEvent) {
        self.sink.emit(event);
    }

    pub(super) fn write(&self, message: &Value) -> AppResult<()> {
        let process = self.process.lock().ok().and_then(|process| process.clone()).and_then(|weak| weak.upgrade());
        Ok(process.ok_or_else(unavailable)?.write(message)?)
    }

    /// Modèle déclaré par le CLI (message `init`, réponse) : annoncé quand il change.
    pub(super) fn launched(&self, model: &Value) {
        let Some(model) = model.as_str().and_then(exact_model) else { return };
        let changed = self.state.lock().is_ok_and(|mut state| {
            let changed = state.model.as_deref() != Some(model);
            state.model = Some(model.to_owned());
            changed
        });
        if changed {
            self.emit(HarnessEvent::Model { model: model.to_owned() });
        }
    }

    pub(super) fn respond(&self, request_id: &str, response: Value) -> AppResult<()> {
        self.write(&json!({ "type": "control_response", "response": { "subtype": "success", "request_id": request_id, "response": response } }))
    }
}
