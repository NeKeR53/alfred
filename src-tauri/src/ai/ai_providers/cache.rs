//! Les fournisseurs déjà résolus, et ce qui les fait relire.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use serde_json::Value;

use crate::ai::api::{LocalEngine, Provider};
use crate::kernel::state::AppState;

/// Fournisseurs déjà résolus (réglage global) : le trousseau n’est lu qu’une fois, pas à chaque lot de vecteurs.
/// Un changement de réglage vide le cache.
pub(super) fn cache() -> &'static Mutex<HashMap<(std::path::PathBuf, String), Provider>> {
    static CACHE: OnceLock<Mutex<HashMap<(std::path::PathBuf, String), Provider>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

pub(super) fn clear_cache(state: &AppState) {
    if let Ok(mut cache) = cache().lock() {
        cache.retain(|(dir, _), _| dir != &state.data_dir);
    }
}

/// Les estampilles « secret » ont changé : les fournisseurs déjà résolus sont relus, l’index du sens se revoit.
pub fn secrets_changed(state: &AppState) {
    clear_cache(state);
    state.ports.all::<dyn LocalEngine>().iter().for_each(|engine| engine.secrets_changed());
    state.emit("ai:providers", Value::Null);
}
