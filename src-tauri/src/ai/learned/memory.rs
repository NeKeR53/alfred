//! Ce qui est gardé en mémoire : le dossier d’une décision, sa tête, ses lectures et la dernière prédiction.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use super::actions_choix;
use super::store::{Kept, Store, Trained};
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

pub(crate) fn store(state: &AppState, id: &str) -> AppResult<Store> {
    Store::open(&state.space()?.root, id)
}

/// Tête chargée et lectures gardées, par dossier de décision : lus une fois sur le disque.
#[derive(Default)]
pub(super) struct Loaded {
    pub(super) trained: Option<Option<Arc<Trained>>>,
    pub(super) reads: Option<HashMap<String, Kept>>,
}

pub(super) fn memory() -> std::sync::MutexGuard<'static, HashMap<String, Loaded>> {
    static MEMORY: OnceLock<Mutex<HashMap<String, Loaded>>> = OnceLock::new();
    MEMORY.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(super) fn memory_key(state: &AppState, id: &str) -> AppResult<String> {
    Ok(format!("{}\u{0}{id}", state.space()?.root.display()))
}

pub(super) fn trained(state: &AppState, id: &str) -> AppResult<Option<Arc<Trained>>> {
    let key = memory_key(state, id)?;
    if let Some(found) = memory().get(&key).and_then(|loaded| loaded.trained.clone()) {
        return Ok(found);
    }
    // Les actions à la voix arrivent apprises : rien à attendre au premier lancement.
    let shipped = || match id {
        actions_choix::ID => actions_choix::shipped(),
        actions_choix::VIDEO_ID => actions_choix::shipped_video(),
        _ => None,
    };
    let found = store(state, id)?.trained()?.or_else(shipped).map(Arc::new);
    memory().entry(key).or_default().trained = Some(found.clone());
    Ok(found)
}

pub(super) fn kept_read(state: &AppState, id: &str, key: &str) -> AppResult<Option<Kept>> {
    let memory_key = memory_key(state, id)?;
    let mut memory = memory();
    let loaded = memory.entry(memory_key).or_default();
    if loaded.reads.is_none() {
        loaded.reads = Some(store(state, id)?.reads());
    }
    Ok(loaded.reads.as_ref().and_then(|reads| reads.get(key).cloned()))
}

pub(super) fn keep_read(state: &AppState, id: &str, key: String, kept: Kept) -> AppResult<()> {
    let memory_key = memory_key(state, id)?;
    let mut memory = memory();
    let loaded = memory.entry(memory_key).or_default();
    if loaded.reads.is_none() {
        loaded.reads = Some(store(state, id)?.reads());
    }
    if let Some(reads) = loaded.reads.as_mut() {
        reads.insert(key, kept);
    }
    Ok(())
}

/// La dernière prédiction faite pour une demande, comparée ensuite au choix d’Alfred ou à la correction.
pub(super) struct Predicted {
    pub(super) choice: String,
    /// Partie seule chez cet agent (`routed`).
    pub(super) routed: bool,
    pub(super) shadow: bool,
}

pub(super) fn predictions() -> std::sync::MutexGuard<'static, HashMap<(String, String), Predicted>> {
    static PREDICTED: OnceLock<Mutex<HashMap<(String, String), Predicted>>> = OnceLock::new();
    PREDICTED.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
