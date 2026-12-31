//! Le contrat du domaine (`api`), tenu par son propre code.

use std::sync::Arc;

use serde_json::Value;

use super::api::{Choices, Entry, Index, Keeping, Recall};
use super::{facts, settings};
use crate::ai::api::MemoryConsent;
use crate::kernel::error::AppResult;
use crate::kernel::ports::Ports;
use crate::kernel::state::AppState;

struct Recalling;

impl Recall for Recalling {
    fn search(&self, state: &AppState, args: &Value) -> AppResult<Value> {
        super::search(state, args)
    }

    fn context(&self, state: &AppState, source: &str) -> AppResult<String> {
        facts::context(state, source)
    }

    fn keep_fact(&self, state: &AppState, source: &str, args: &Value) -> AppResult<Value> {
        facts::agent_tool(state, source, args)
    }
}

struct Kept;

impl Keeping for Kept {
    fn notes(&self, state: &AppState, source: &str) -> AppResult<bool> {
        super::notes(state, source)
    }

    fn remember(&self, state: &AppState, entry: &Entry) -> AppResult<Option<String>> {
        super::remember(state, entry)
    }

    fn forget_entry(&self, state: &AppState, relative: &str) -> AppResult<()> {
        super::forget_entry(state, relative)
    }

    fn capture_event(&self, state: &AppState, module: &str, event: &str, payload: &Value) {
        super::capture_event(state, module, event, payload);
    }

    fn has_file(&self, state: &AppState, relative: &str) -> AppResult<bool> {
        super::has_file(state, relative)
    }

    fn keep_exchanges(&self, state: &AppState, source: &str, relative: &str, title: &str, month: &str, body: &str) -> AppResult<()> {
        super::keep_exchanges(state, source, relative, title, month, body)
    }

    fn drop_file(&self, state: &AppState, relative: &str) -> AppResult<()> {
        super::drop_file(state, relative)
    }
}

struct Chosen;

impl Choices for Chosen {
    fn noted(&self, state: &AppState, source: &str) -> AppResult<bool> {
        Ok(settings::load(state)?.noted(source))
    }

    fn set_noted(&self, state: &AppState, source: &str, noted: bool) -> AppResult<()> {
        super::set_noted(state, source, noted)
    }

}

struct Searchable;

impl Index for Searchable {
    fn has_vectors(&self, state: &AppState) -> bool {
        super::has_vectors(state)
    }

    fn vector_model(&self, state: &AppState) -> AppResult<Option<String>> {
        super::vector_model(state)
    }

    fn refresh(&self) {
        super::kick();
    }
}

struct OnlineConsent;

impl MemoryConsent for OnlineConsent {
    fn uses_online(&self, state: &AppState) -> AppResult<bool> {
        Ok(settings::load(state)?.online)
    }

    fn allow_online(&self, state: &AppState) -> AppResult<()> {
        settings::allow_online(state)
    }
}

/// Donne au reste d’Alfred ce que ce domaine sait faire.
pub fn register(ports: &Ports) {
    ports.provide::<dyn MemoryConsent>(Arc::new(OnlineConsent));
    ports.provide::<dyn Recall>(Arc::new(Recalling));
    ports.provide::<dyn Keeping>(Arc::new(Kept));
    ports.provide::<dyn Choices>(Arc::new(Chosen));
    ports.provide::<dyn Index>(Arc::new(Searchable));
}
