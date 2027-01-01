//! Le téléchargement des modèles et leur état, pour la page et pour Réglages.

use std::sync::Arc;

use serde_json::{json, Value};

use super::process::{engine_of, installed_pair, lock};
use super::models::{model_error, Engine, DOWNLOAD_BYTES, EMBEDDING, EMBEDDING_BYTES, EVENT, MODEL, MODEL_SIZE_MB, VOICES, VOICES_BYTES};
use crate::ai::api::{short_revision, LocalModels};
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;
use crate::meetings::live;

pub fn model_status(state: &AppState) -> Value {
    let installed = engine_of(state).and_then(|engine| installed_pair(&state.data_dir, engine));
    let current = lock();
    let downloading = current.downloading.filter(|_| !current.quiet);
    let status = if downloading.is_some() {
        "downloading"
    } else if current.damaged.is_some() {
        "damaged"
    } else if installed.is_some() {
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
        "error": current.error,
        "damaged": current.damaged.as_ref().map(|(_, message)| message),
        "revision": installed.map(|(voices, _)| short_revision(&voices.revision)),
    })
}

/// Attente au démarrage d’Alfred avant le téléchargement de fond : le démarrage passe d’abord, puis l’aiguilleur.
const STARTUP_DELAY: std::time::Duration = std::time::Duration::from_secs(60);

/// Un poste qui sépare déjà les voix avec les modèles d’avant reçoit Nemotron en arrière-plan, une fois par lancement
/// d’Alfred. Ce qui est installé sert en attendant. Une panne va au journal : le prochain lancement réessaie.
pub fn ensure_after_startup(state: &Arc<AppState>) {
    if cfg!(test) {
        return;
    }
    let state = Arc::downgrade(state);
    let _ = std::thread::Builder::new().name("voices-download".into()).spawn(move || {
        std::thread::sleep(STARTUP_DELAY);
        let Some(state) = state.upgrade() else { return };
        if installed_pair(&state.data_dir, Engine::Windows).is_some() && VOICES.installed(&state.data_dir).is_none() {
            log::info!("Séparation des voix : nouveau modèle, téléchargement en arrière-plan ({} Mo)", VOICES_BYTES / (1024 * 1024));
            fetch(state, true);
        }
    });
}

/// Télécharge les deux modèles, en vérifiant chaque fichier.
pub fn download(state: Arc<AppState>) {
    fetch(state, false);
}

fn fetch(state: Arc<AppState>, quiet: bool) {
    {
        let mut current = lock();
        if current.downloading.is_some() {
            // Demandé pendant le téléchargement de fond : il se montre.
            current.quiet &= quiet;
            return;
        }
        current.downloading = Some((0, DOWNLOAD_BYTES));
        current.quiet = quiet;
        current.error = None;
    }
    crate::kernel::blocking::spawn(async move {
        let mut result = Ok(String::new());
        for (spec, offset, bytes) in [(&VOICES, 0, VOICES_BYTES), (&EMBEDDING, VOICES_BYTES, EMBEDDING_BYTES)] {
            // En arrière-plan, l’empreinte est déjà là : elle ne change pas toute seule.
            if quiet && spec.installed(&state.data_dir).is_some() {
                continue;
            }
            let notifier = state.clone();
            let notified = std::sync::atomic::AtomicU64::new(0);
            let models = state.port::<dyn LocalModels>();
            result = models.fetch(spec, &state, bytes, &model_error, Box::new(move |received, _| {
                lock().downloading = Some((offset + received, DOWNLOAD_BYTES));
                if received >= notified.load(std::sync::atomic::Ordering::Relaxed) + 2 * 1024 * 1024 {
                    notified.store(received, std::sync::atomic::Ordering::Relaxed);
                    live::emit(&notifier, EVENT, Value::Null);
                }
            }))
            .await;
            if result.is_err() {
                break;
            }
        }
        {
            let mut current = lock();
            current.downloading = None;
            let error = result.err().map(|error| error.message);
            if let Some(error) = &error {
                log::warn!("{error}");
            } else {
                current.damaged = None;
            }
            current.error = error.filter(|_| !current.quiet);
        }
        live::emit(&state, EVENT, Value::Null);
    });
}

pub async fn handle(state: &Arc<AppState>, command: &str, _args: &Value) -> Option<AppResult<Value>> {
    match command {
        "meetings.diarization.model" => Some(Ok(model_status(state))),
        "meetings.diarization.download" => Some({
            download(state.clone());
            Ok(model_status(state))
        }),
        _ => None,
    }
}
