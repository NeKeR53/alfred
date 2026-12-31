//! Le contrat du domaine (`api`), tenu par son propre code.

use std::collections::HashMap;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde_json::Value;

use super::api::AutomationDirectory;
use super::handover;
use crate::agents::api::{Assignments, Dependency, Handover, Moved, Responsible};
use crate::functions::api::StateWatchers;
use crate::kernel::error::AppResult;
use crate::kernel::ports::Ports;
use crate::kernel::space::Space;
use crate::kernel::state::AppState;

struct Watchers;

impl StateWatchers for Watchers {
    fn watched_states(&self, state: &AppState) -> Vec<(String, Value)> {
        super::state_watchers(state)
    }

    fn state_changed(&self, state: &Arc<AppState>, payload: &Value) {
        super::state_changed(state, payload);
    }
}

struct Directory;

impl AutomationDirectory for Directory {
    fn name_of(&self, state: &AppState, id: &str) -> Option<String> {
        super::name_of(state, id)
    }
}

impl Assignments for Directory {
    fn names(&self, state: &AppState) -> AppResult<Vec<(String, String)>> {
        super::agent_automations(state)
    }

    fn list(&self, state: &AppState) -> AppResult<Value> {
        super::agent_list(state)
    }

    fn unseen_failures(&self, state: &AppState, agents: &[Responsible]) -> HashMap<String, usize> {
        super::unseen_failures_of(state, agents)
    }
}

struct Successions;

impl Handover for Successions {
    fn dependencies(&self, state: &AppState, space: &Space, agent: &str, card: &[String]) -> AppResult<Vec<Dependency>> {
        handover::dependencies(state, space, agent, card)
    }

    fn hand_over(&self, state: &AppState, space: &Space, heir: Option<&str>, depending: &[Dependency], renames: &HashMap<String, String>) -> AppResult<Vec<Moved>> {
        handover::hand_over(state, space, heir, depending, renames)
    }

    fn take_back(&self, state: &AppState, space: &Space, moved: &[Moved]) -> AppResult<Vec<String>> {
        handover::take_back(state, space, moved)
    }

    fn stop_all<'a>(&'a self, state: &'a Arc<AppState>, space: &'a Space, ids: &'a [String]) -> BoxFuture<'a, Vec<String>> {
        Box::pin(handover::stop_all(state, space, ids))
    }
}

/// Donne au reste d’Alfred ce que ce domaine sait faire.
pub fn register(ports: &Ports) {
    ports.provide::<dyn StateWatchers>(Arc::new(Watchers));
    ports.provide::<dyn AutomationDirectory>(Arc::new(Directory));
    ports.provide::<dyn Assignments>(Arc::new(Directory));
    ports.provide::<dyn Handover>(Arc::new(Successions));
}
