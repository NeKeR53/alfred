//! Ce que chaque pilote reçoit pour démarrer.

use std::path::PathBuf;
use std::sync::Arc;

use super::{Sink, StartOptions};
use crate::kernel::state::AppState;

/// Ce que chaque pilote reçoit pour démarrer.
pub struct Launch {
    pub state: Arc<AppState>,
    pub options: StartOptions,
    pub program: PathBuf,
    pub sink: Sink,
    /// Jeton des outils d’Alfred de cette session, placé dans l’environnement du CLI, jamais dans ses arguments.
    pub token: Option<String>,
    pub port: u16,
    /// Poignée de la session : nom de son fichier de consignes, clé du registre.
    pub handle: String,
    /// Retire la session du registre.
    pub forget: fn(&AppState, &str),
}

impl Launch {
    /// Prévient le registre que le processus s’est arrêté de lui-même.
    pub fn on_exit(&self) -> impl FnOnce() + Send + 'static {
        let (state, handle, forget) = (self.state.clone(), self.handle.clone(), self.forget);
        move || forget(&state, &handle)
    }
}
