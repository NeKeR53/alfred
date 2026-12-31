//! « Silence pendant une heure » : Alfred ne parle plus de lui-même et n’envoie plus de notification au système, comme
//! en « Ne pas déranger » (AP-134) : il répond encore à qui lui parle. Son icône reste barrée, et tout revient seul à
//! l’heure dite, ou sur un ordre.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

use chrono::{Local, TimeZone};
use serde_json::{json, Value};

use super::{Desk, Done};
use crate::kernel::error::AppResult;
use crate::kernel::i18n::tr;
use crate::kernel::contracts::user::Activity;
use crate::voice::api::Silencing;
use crate::kernel::state::AppState;

const SETTING: &str = "desk.silenceUntil";
/// La fin du silence, en millisecondes ; 0 : aucun.
static UNTIL: AtomicI64 = AtomicI64::new(0);

pub(super) fn until() -> Option<i64> {
    Some(UNTIL.load(Ordering::SeqCst)).filter(|until| *until > 0)
}

pub fn active() -> bool {
    until().is_some_and(|until| until > chrono::Utc::now().timestamp_millis())
}

fn keep(state: &AppState, until: i64) -> AppResult<()> {
    let db = state.app_db()?;
    crate::kernel::app_db::set_setting(&db, SETTING, &if until > 0 { json!(until) } else { Value::Null })?;
    UNTIL.store(until, Ordering::SeqCst);
    Ok(())
}

/// Au démarrage : un silence demandé avant l’arrêt tient toujours.
pub fn restore(state: &AppState) {
    let kept = state.app_db.lock().ok().and_then(|db| crate::kernel::app_db::get_setting(&db, SETTING).ok().flatten());
    if let Some(until) = kept.and_then(|value| value.as_i64()) {
        UNTIL.store(until, Ordering::SeqCst);
    }
}

pub(super) fn start(state: &Arc<AppState>, seconds: u64) -> AppResult<Done> {
    let now = chrono::Utc::now().timestamp_millis();
    let before = until().filter(|before| *before > now);
    let until = now.saturating_add((seconds.clamp(1, 7 * 86_400) * 1000) as i64);
    keep(state, until)?;
    state.port::<dyn Silencing>().hush_now();
    state.port::<dyn Activity>().schedules_changed(state);
    state.port::<dyn Activity>().sound_changed();
    let at = Local.timestamp_millis_opt(until).earliest().unwrap_or_else(Local::now);
    let hour = super::clock::hour_of(at);
    let undo = before.map_or(Desk::SilenceEnd, |before| Desk::Silence(((before - now) as u64).div_ceil(1000)));
    Ok(Done::shown(tr(&crate::kernel::i18n::fr(format!("Silence jusqu’à {hour}")))).undone_by(undo))
}

pub(super) fn end(state: &Arc<AppState>) -> AppResult<Done> {
    let now = chrono::Utc::now().timestamp_millis();
    let before = until().filter(|before| *before > now);
    keep(state, 0)?;
    state.port::<dyn Activity>().sound_changed();
    let done = Done::shown(tr("Fin du silence"));
    Ok(match before {
        Some(before) => done.undone_by(Desk::Silence(((before - now) as u64).div_ceil(1000))),
        None => done,
    })
}

/// L’heure est passée : retour normal.
pub(super) fn end_due(state: &Arc<AppState>, now: i64) {
    if until().is_some_and(|until| until <= now) {
        if let Err(error) = keep(state, 0) {
            log::warn!("Fin du silence non gardée : {}", error.message);
            UNTIL.store(0, Ordering::SeqCst);
        }
        state.port::<dyn Activity>().sound_changed();
    }
}
