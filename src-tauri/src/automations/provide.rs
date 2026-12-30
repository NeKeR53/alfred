//! Le contrat du domaine (`api`), tenu par son propre code.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;

use super::api::{AutomationDirectory, Responsible, StateTriggers};
use crate::error::AppResult;
use crate::ports::Ports;
use crate::state::AppState;

struct Watchers;

impl StateTriggers for Watchers {
    fn watched_states(&self, state: &AppState) -> Vec<(String, Value)> {
        super::state_watchers(state)
    }

    fn state_changed(&self, state: &Arc<AppState>, payload: &Value) {
        super::state_changed(state, payload);
    }
}

struct Directory;

impl AutomationDirectory for Directory {
    fn names(&self, state: &AppState) -> AppResult<Vec<(String, String)>> {
        super::agent_automations(state)
    }

    fn list(&self, state: &AppState) -> AppResult<Value> {
        super::agent_list(state)
    }

    fn name_of(&self, state: &AppState, id: &str) -> Option<String> {
        super::name_of(state, id)
    }

    fn unseen_failures(&self, state: &AppState, agents: &[Responsible]) -> HashMap<String, usize> {
        super::unseen_failures_of(state, agents)
    }
}

/// Donne au reste d’Alfred ce que ce domaine sait faire.
pub fn register(ports: &Ports) {
    ports.provide::<dyn StateTriggers>(Arc::new(Watchers));
    ports.provide::<dyn AutomationDirectory>(Arc::new(Directory));
}
