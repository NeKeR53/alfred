//! L’état du modèle : chargé, en téléchargement, abîmé ou absent.

use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{json, Value};

use super::engine::Engine;
use super::spec::{model_error, MODEL, MODEL_BYTES, MODEL_SIZE_MB, SPEC};
use crate::ai::model_files::{short_revision, Installed};
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

#[derive(Default)]
pub(super) struct ModelState {
    pub(super) loaded: Option<Arc<Engine>>,
    pub(super) downloading: Option<(u64, u64)>,
    /// Échec du dernier téléchargement.
    pub(super) error: Option<String>,
    /// Modèle installé qu’Alfred n’a pas pu charger (format non pris en charge, fichier illisible).
    pub(super) damaged: Option<String>,
}

pub(super) fn model_state() -> &'static Mutex<ModelState> {
    static STATE: OnceLock<Mutex<ModelState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(ModelState::default()))
}

pub(super) fn lock() -> AppResult<std::sync::MutexGuard<'static, ModelState>> {
    model_state().lock().map_err(|_| model_error("indisponible"))
}

pub(super) fn installed(state: &AppState) -> Option<Installed> {
    SPEC.installed(&state.data_dir)
}

pub fn model_status(state: &AppState) -> Value {
    let current = model_state().lock().ok();
    let downloading = current.as_ref().and_then(|current| current.downloading);
    let error = current.as_ref().and_then(|current| current.error.clone());
    let damaged = current.as_ref().and_then(|current| current.damaged.clone());
    let loaded = current.as_ref().is_some_and(|current| current.loaded.is_some());
    let status = if downloading.is_some() {
        "downloading"
    } else if loaded {
        "ready"
    } else if damaged.is_some() {
        "damaged"
    } else if installed(state).is_some() {
        "ready"
    } else {
        "missing"
    };
    json!({
        "model": MODEL,
        "sizeMb": MODEL_SIZE_MB,
        "status": status,
        "received": downloading.map(|(received, _)| received),
        "total": downloading.map(|(_, total)| total),
        "error": error,
        "damaged": damaged,
        "revision": installed(state).map(|installed| short_revision(&installed.revision)),
    })
}

/// Télécharge la dernière révision du modèle depuis la source des modèles (Hugging Face ou un miroir), fichier par
/// fichier, en vérifiant chacun avec l’empreinte ou la taille que la source annonce.
pub fn download(state: Arc<AppState>) -> AppResult<()> {
    {
        let mut current = lock()?;
        if current.downloading.is_some() {
            return Ok(());
        }
        current.downloading = Some((0, MODEL_BYTES));
        current.error = None;
    }
    crate::kernel::blocking::spawn(async move {
        let notified = std::sync::atomic::AtomicU64::new(0);
        let notifier = state.clone();
        let result = crate::ai::model_files::fetch(&SPEC, &state, MODEL_BYTES, model_error, move |received, total| {
            if let Ok(mut current) = model_state().lock() {
                current.downloading = Some((received, total));
            }
            if received >= notified.load(std::sync::atomic::Ordering::Relaxed) + 8 * 1024 * 1024 {
                notified.store(received, std::sync::atomic::Ordering::Relaxed);
                notifier.emit("decisions:changed", Value::Null);
            }
        })
        .await;
        if let Ok(mut current) = model_state().lock() {
            current.downloading = None;
            current.error = result.as_ref().err().map(|error| error.message.clone());
            if result.is_ok() {
                // La révision téléchargée sera chargée au prochain usage.
                current.damaged = None;
                current.loaded = None;
            }
        }
        state.emit("decisions:changed", Value::Null);
    });
    Ok(())
}
