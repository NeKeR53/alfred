//! Au démarrage d’Alfred : les réunions coupées se ferment, le son ancien s’efface, les suites reprennent.

use std::sync::Arc;
use std::time::Duration;

use super::adapters::store;
use super::folder::{audio_path, SAMPLE_RATE};
use super::stored::db;
use super::adapters::audio_file;
use super::{diarize, followup, identity, library};
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

/// Le démarrage passe d’abord : les empreintes effacées quittent la base après le premier affichage.
const PRINTS_AFTER_START: Duration = Duration::from_secs(10);

/// Au démarrage d’Alfred : une réunion restée « en cours » (Alfred fermé pendant un enregistrement ou un
/// traitement) garde son son ; elle est marquée prête avec un message, et sa séparation des voix peut être relancée.
pub fn start(state: Arc<AppState>) {
    diarize::ensure_after_startup(&state);
    crate::kernel::blocking::spawn(async move {
        let state2 = state.clone();
        let _ = tokio::task::spawn_blocking(move || -> AppResult<()> {
            let db = db(&state2)?;
            for meeting in store::list(&db)? {
                let status = meeting["status"].as_str().unwrap_or_default();
                if matches!(status, "recording" | "importing" | "transcribing" | "diarizing") {
                    let id = meeting["id"].as_str().unwrap_or_default();
                    let duration = audio_file::samples(&audio_path(&state2, id)) * 1000 / SAMPLE_RATE;
                    store::set_duration(&db, id, duration)?;
                    store::set_status(&db, id, "ready", None)?;
                    identity::drop_prints(&db, id)?;
                    store::set_notice(&db, id, Some(crate::kernel::i18n::fr("Alfred a été fermé pendant le traitement : la transcription s’arrête là où elle en était. Le son est gardé ; relancez la séparation des voix si besoin.")))?;
                }
            }
            Ok(())
        })
        .await;
        tokio::time::sleep(PRINTS_AFTER_START).await;
        let sounds = state.clone();
        crate::kernel::blocking::spawn(async move {
            loop {
                let state = sounds.clone();
                if let Ok(Err(error)) = tokio::task::spawn_blocking(move || library::erase_old_sound(&state, chrono::Utc::now())).await {
                    log::warn!("Son des conversations non effacé, nouvel essai demain ({})", error.message);
                }
                tokio::time::sleep(Duration::from_secs(24 * 3600)).await;
            }
        });
        followup::resume(&state);
        let state3 = state.clone();
        let erased = tokio::task::spawn_blocking(move || identity::erase_old_prints(&*db(&state3)?)).await;
        match erased {
            Ok(Ok(Some(count))) if count > 0 => log::info!("Réunions d’avant : {count} empreintes de voix retirées ; les voix gardées exprès restent. Leurs dernières traces quittent le fichier de la base au prochain démarrage"),
            Ok(Err(error)) => log::warn!("Réunions d’avant : empreintes non effacées, Alfred réessaiera au prochain démarrage ({})", error.message),
            _ => {}
        }
    });
}
