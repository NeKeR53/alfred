//! Les réunions gardées : lire, supprimer, et effacer le son des conversations finies.

use serde_json::{json, Value};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;
use crate::meetings::api::MeetingScreen;

use super::activity::activity;
use super::adapters::{store, files};
use super::folder::dir;
use super::live::CHANGED;
use super::status::changed;
use super::stored::{db, meeting_of, valid_id};
use super::{kept_followup, live};

/// Le son d’une conversation finie reste ce temps ; son texte, toujours.
pub(crate) const SOUND_KEPT_DAYS: i64 = 7;

/// Efface le son des conversations finies depuis plus de [`SOUND_KEPT_DAYS`] jours à `now`. Le texte et les voix gardées
/// restent. Rend leur nombre.
pub(crate) fn erase_old_sound(state: &AppState, now: chrono::DateTime<chrono::Utc>) -> AppResult<usize> {
    let conversations = store::conversations_with_sound(&*db(state)?)?;
    let mut erased = 0;
    for (id, created, duration_ms, until) in conversations {
        // Fermé pendant l’enregistrement : la date se compte depuis la fin, lue dans la base.
        let until = until.and_then(|text| chrono::DateTime::parse_from_rfc3339(&text).ok()).map(|at| at.with_timezone(&chrono::Utc)).or_else(|| {
            let started = chrono::DateTime::parse_from_rfc3339(&created).ok()?.with_timezone(&chrono::Utc);
            Some(started + chrono::Duration::milliseconds(duration_ms) + chrono::Duration::days(SOUND_KEPT_DAYS))
        });
        if !until.is_some_and(|until| until <= now) || activity().busy.contains_key(&id) {
            continue;
        }
        let folder = dir(state, &id);
        let sounds = [folder.join("audio.wav"), folder.join("tracks.wav")];
        if files::has_any_sound(&sounds) {
            sounds.iter().for_each(|file| files::remove_sound(file));
            erased += 1;
            changed(state, &id);
        }
    }
    Ok(erased)
}

pub(super) fn get(state: &AppState, id: &str) -> AppResult<Value> {
    valid_id(id)?;
    let db = db(state)?;
    let mut meeting = meeting_of(&db, id)?;
    meeting["segments"] = json!(store::segments(&db, id)?);
    meeting["speakers"] = json!(store::speakers(&db, id)?);
    meeting["progress"] = json!(activity().busy.get(id).copied());
    kept_followup::show(&db, id, &mut meeting)?;
    Ok(meeting)
}

pub(super) fn list(state: &AppState) -> AppResult<Value> {
    let rows = store::list(&*db(state)?)?;
    let busy = activity().busy.clone();
    Ok(json!(rows
        .into_iter()
        .map(|mut row| {
            let progress = row["id"].as_str().and_then(|id| busy.get(id).copied());
            row["progress"] = json!(progress);
            if let Some(object) = row.as_object_mut() {
                object.remove("summary");
            }
            row
        })
        .collect::<Vec<_>>()))
}

pub(super) fn delete(state: &AppState, id: &str) -> AppResult<Value> {
    valid_id(id)?;
    if activity().recording.as_ref().is_some_and(|(current, _)| current == id) {
        return Err(AppError::new("Arrêtez l’enregistrement avant de supprimer la réunion."));
    }
    if activity().busy.contains_key(id) {
        activity().cancelled.insert(id.to_string());
        return Err(AppError::new("Cette réunion est encore en cours de traitement : réessayez quand elle sera prête."));
    }
    let memory = kept_followup::load(&*db(state)?, id).ok().flatten().and_then(|followup| followup.memory);
    store::delete(&*db(state)?, id)?;
    kept_followup::forget(state, memory);
    state.port::<dyn MeetingScreen>().forget_meeting(state, id);
    // Le son part à la corbeille du système, jamais définitivement.
    let folder = dir(state, id);
    if files::has_folder(&folder) {
        if let Err(error) = files::trash_folder(&folder) {
            log::warn!("Réunion {id} : dossier pas mis à la corbeille ({error})");
        }
    }
    live::emit(state, CHANGED, json!({ "id": id, "deleted": true }));
    Ok(Value::Null)
}
