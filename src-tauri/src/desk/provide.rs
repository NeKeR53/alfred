//! Le contrat du domaine (`api`), tenu par son propre code.

use std::sync::Arc;

use futures_util::future::BoxFuture;

use super::api::{Computer, Desk, Done, Silence, Timers};
use crate::kernel::error::AppResult;
use crate::kernel::ports::Ports;
use crate::kernel::state::AppState;
use crate::voice::api::AskedSilence;

struct Gestures;
struct Clocks;
struct Quiet;

impl Computer for Gestures {
    fn make<'a>(&'a self, state: &'a Arc<AppState>, order: Desk) -> BoxFuture<'a, AppResult<Done>> {
        Box::pin(super::make(state, order))
    }
}

impl Timers for Clocks {
    fn next_due(&self, state: &AppState) -> Option<i64> {
        super::next_due(state)
    }

    fn due(&self, state: &Arc<AppState>, now: i64) {
        super::due(state, now);
    }
}

impl Silence for Quiet {
    fn silenced(&self) -> bool {
        super::silence::active()
    }

    fn restore(&self, state: &AppState) {
        super::silence::restore(state);
    }
}

impl AskedSilence for Quiet {
    fn silenced(&self) -> bool {
        super::silence::active()
    }
}

/// Donne au reste d’Alfred ce que ce domaine sait faire.
pub fn register(ports: &Ports) {
    ports.provide::<dyn Computer>(Arc::new(Gestures));
    ports.provide::<dyn Timers>(Arc::new(Clocks));
    ports.provide::<dyn Silence>(Arc::new(Quiet));
    ports.provide::<dyn AskedSilence>(Arc::new(Quiet));
}
