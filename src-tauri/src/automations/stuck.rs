//! Une automatisation qui n’avance plus (AP-185) : elle se dit une fois, puis s’oublie au premier passage réussi.

use chrono::{DateTime, Local};
use crate::kernel::state::AppState;
use serde_json::{Value, json};
use std::sync::Arc;
use super::adapters::store::{clear_stuck, lock_db, set_stuck};
use super::definition::Automation;
use super::slot::{passage, passage_key, refusals};
use super::owners;

/// Refus « le passage précédent n’est pas fini » d’affilée avant d’en prévenir.
const REFUSALS_TOLD: u32 = 3;

/// La place est prise : au troisième refus d’affilée, l’utilisateur est prévenu, une fois. Un agent au travail ne compte
/// pas : il a sa propre durée, et son échéance le libère.
pub(super) fn refused(state: &Arc<AppState>, space: &str, automation: &Automation) {
    let holder = passage(space, &automation.id);
    if holder.as_ref().is_some_and(|holder| holder.conversation.lock().is_ok_and(|known| known.is_some())) {
        return;
    }
    let key = passage_key(space, &automation.id);
    let count = refusals().lock().ok().map(|mut refusals| {
        let count = refusals.entry(key).or_default();
        *count += 1;
        *count
    });
    if count != Some(REFUSALS_TOLD) {
        return;
    }
    let since = holder.map_or_else(crate::kernel::app_db::now, |holder| holder.since.clone());
    let (state, space, automation) = (state.clone(), space.to_string(), automation.clone());
    // Hors du fil appelant : la pastille, que ce message touche à la fin, peut ne pas répondre.
    std::thread::spawn(move || {
        if let Some(told) = stuck(&state, &space, &automation, &since, None) {
            told.tell(&state);
        }
    });
}

/// Ce qui reste à dire dans la pastille, après l’alerte.
pub(super) struct Told {
    owner: String,
    title: String,
}

impl Told {
    pub(super) fn tell(&self, state: &Arc<AppState>) {
        let title = crate::kernel::i18n::translate(&self.title);
        state.port::<dyn crate::kernel::contracts::user::Attention>().tell(state, crate::kernel::contracts::user::News { agent: &self.owner, title: &title, failed: true, ..Default::default() });
    }
}

/// L’heure de `since` (ISO), telle qu’on la dit : avec le jour s’il n’est pas d’aujourd’hui.
fn clock(since: &str) -> String {
    let Ok(at) = DateTime::parse_from_rfc3339(since) else { return since.to_string() };
    let at = at.with_timezone(&Local);
    at.format(if at.date_naive() == Local::now().date_naive() { "%H:%M" } else { "%d/%m %H:%M" }).to_string()
}

/// Note que l’automatisation n’avance plus depuis `since`, et le dit par le chemin des alertes (A-32). Une seule fois
/// tant que rien n’a réussi.
pub(super) fn stuck(state: &Arc<AppState>, space: &str, automation: &Automation, since: &str, report: Option<i64>) -> Option<Told> {
    let owner = owners::owner_of(automation, &owners::trigger_owners(state));
    let first = lock_db(state).and_then(|db| set_stuck(&db, space, &automation.id, since));
    if !first.unwrap_or(false) {
        return None;
    }
    let title = crate::kernel::i18n::fr(format!("« {} » n’a pas été fait depuis {}.", automation.name, clock(since)));
    state.emit(
        "automation:alert",
        json!({
            "kind": "stuck",
            "automation": automation.id,
            "name": automation.name,
            "owner": owner,
            "ownerName": owners::owner_name(state, &owner),
            "since": since,
            "report": report,
        }),
    );
    state.emit(crate::agents::api::CHANGED, Value::Null);
    Some(Told { owner, title })
}

/// Un passage a réussi : vrai si l’utilisateur avait été prévenu que rien n’avançait.
pub(super) fn mended(state: &AppState, space: &str, id: &str) -> bool {
    lock_db(state)
        .and_then(|db| clear_stuck(&db, space, id))
        .unwrap_or(false)
}
