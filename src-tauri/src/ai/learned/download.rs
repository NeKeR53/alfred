//! Le modèle manque : le télécharger en arrière-plan, dire une panne une fois, puis apprendre ce qui attend.

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use super::decide::refresh_all;
use super::model::{installed, lock, model_error, ENGINE, ENGINE_BYTES, MODEL_SIZE_MB, READER, READER_BYTES, preload};
use crate::ai::adapters::model_store;
use crate::kernel::contracts::user::{Attention, News};
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

/// Attente au démarrage d’Alfred avant le téléchargement de fond : le démarrage passe d’abord.
const STARTUP_DELAY: Duration = Duration::from_secs(20);

/// Télécharge le modèle s’il manque, en arrière-plan, une fois par lancement d’Alfred : au premier usage de la
/// pastille, ou au démarrage si la pastille est active. Écart voulu au « téléchargé à la demande » des autres modèles
/// (`docs/modeles.md`), demandé par Alexandre : l’aiguilleur doit servir sans manipulation. Un modèle installé n’est
/// jamais mis à jour tout seul. Une panne se dit une seule fois, jusqu’à la prochaine réussite, et ne bloque rien : Alfred traite les demandes comme avant.
pub fn ensure(state: &Arc<AppState>) {
    static TRIED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if cfg!(test) || installed(state).is_some() || lock().downloading.is_some() || TRIED.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return;
    }
    log::info!("Aiguilleur de la pastille : modèle absent, téléchargement en arrière-plan ({MODEL_SIZE_MB} Mo)");
    if let Err(error) = fetch_all(state.clone(), true) {
        log::warn!("{}", error.message);
    }
}

/// [`ensure`] quelques secondes après le démarrage d’Alfred.
pub fn ensure_after_startup(state: &Arc<AppState>) {
    if cfg!(test) {
        return;
    }
    let state = Arc::downgrade(state);
    let _ = std::thread::Builder::new().name("learned-download".into()).spawn(move || {
        std::thread::sleep(STARTUP_DELAY);
        if let Some(state) = state.upgrade() {
            ensure(&state);
            refresh_all(&state);
        }
    });
}

/// Réglage : la panne du téléchargement a été dite. Effacé quand il réussit.
const TOLD_SETTING: &str = "learned.downloadTold";

/// Note l’issue du téléchargement ; vrai à la première panne depuis la dernière réussite.
fn first_failure(state: &AppState, failed: bool) -> AppResult<bool> {
    let db = state.app_db()?;
    if !failed {
        model_store::forget(&db, TOLD_SETTING)?;
        return Ok(false);
    }
    model_store::note_once(&db, TOLD_SETTING)
}

/// Une information, dite une seule fois et non à chaque lancement : il n’y a rien à faire, Alfred réessaie seul. La
/// cause est dans les Réglages (`status`) et au journal technique.
fn tell_once(state: &Arc<AppState>) {
    if !first_failure(state, true).unwrap_or(false) {
        return;
    }
    let title = crate::kernel::i18n::tr("Le choix automatique de l’agent n’est pas encore prêt : son modèle n’a pas pu se télécharger. Alfred traite vos demandes comme avant et réessaiera seul.");
    state.port::<dyn Attention>().tell(state, News { agent: crate::ai::api::ALFRED, title: &title, bell: true, ..Default::default() });
}

/// Télécharge le lecteur puis le moteur, fichier par fichier, vérifiés par la source.
pub fn download(state: Arc<AppState>) -> AppResult<()> {
    fetch_all(state, false)
}

fn fetch_all(state: Arc<AppState>, automatic: bool) -> AppResult<()> {
    {
        let mut current = lock();
        if current.downloading.is_some() {
            return Ok(());
        }
        current.downloading = Some((0, ENGINE_BYTES + READER_BYTES));
        current.error = None;
    }
    crate::kernel::blocking::spawn(async move {
        let mut result = Ok(String::new());
        let mut before = 0;
        for (spec, bytes) in [(&READER, READER_BYTES), (&ENGINE, ENGINE_BYTES)] {
            let notifier = state.clone();
            let offset = before;
            let notified = std::sync::atomic::AtomicU64::new(0);
            result = crate::ai::model_files::fetch(spec, &state, bytes, model_error, move |received, _| {
                lock().downloading = Some((offset + received, ENGINE_BYTES + READER_BYTES));
                if received >= notified.load(std::sync::atomic::Ordering::Relaxed) + 8 * 1024 * 1024 {
                    notified.store(received, std::sync::atomic::Ordering::Relaxed);
                    notifier.emit("learned:changed", Value::Null);
                }
            })
            .await;
            before += bytes;
            if result.is_err() {
                break;
            }
        }
        let mut current = lock();
        current.downloading = None;
        current.error = result.as_ref().err().map(|error| error.message.clone());
        if result.is_ok() {
            current.damaged = None;
            current.loaded = None;
        }
        drop(current);
        state.emit("learned:changed", Value::Null);
        match result {
            Ok(_) => {
                log::info!("Aiguilleur de la pastille : modèle téléchargé ({MODEL_SIZE_MB} Mo)");
                let _ = first_failure(&state, false);
                // Les exemples de départ s’apprennent tout de suite ; le processus se charge pour la première demande.
                refresh_all(&state);
                preload(&state);
            }
            Err(error) if automatic => {
                log::warn!("Aiguilleur de la pastille : téléchargement impossible : {}", error.message);
                tell_once(&state);
            }
            Err(_) => {}
        }
    });
    Ok(())
}

/// L’utilisateur commence à parler ou à écrire à Alfred : le modèle se charge et les décisions se mettent à jour pendant
/// ce temps. Sa demande ne les attendra pas.
pub fn ready(state: &Arc<AppState>) {
    ensure(state);
    preload(state);
    refresh_all(state);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_download_is_told_once_until_it_succeeds() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        assert!(first_failure(&state, true).unwrap());
        assert!(!first_failure(&state, true).unwrap(), "au lancement suivant, rien");
        drop(state);
        let state = AppState::new(&dir.path().join("data")).unwrap();
        assert!(!first_failure(&state, true).unwrap());
        first_failure(&state, false).unwrap();
        assert!(first_failure(&state, true).unwrap(), "réussi entre-temps : une nouvelle panne se dit");
    }
}
