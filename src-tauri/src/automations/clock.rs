//! L’horloge des plannings et les déclencheurs d’état.

#[cfg(test)]
use std::time::Duration;
#[cfg(test)]
use crate::automations::instant;
use chrono::{DateTime, Local, NaiveDateTime, Utc};
use crate::kernel::state::AppState;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock};
use super::adapters::store::{load_all, lock_db};
use super::cron::{Cron, WAKE_EVERY, minute_of, to_local};
use super::definition::{Automation, Trigger};
use super::execution::run;
use super::origin::Origin;
use super::slot::{fired, is_running};
use super::listening;
use super::timed;
use super::supervision;
use super::catch_up;
use super::net;

/// Vrai quand la panne est neuve : une base qui reste illisible ne se note pas à chaque seconde. Une lecture réussie
/// la referme.
pub(super) fn new_outage(space: &str, failed: bool) -> bool {
    static DOWN: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    let Ok(mut down) = DOWN.get_or_init(Default::default).lock() else { return false };
    if failed {
        down.insert(space.to_string())
    } else {
        down.remove(space);
        false
    }
}

/// Les automatisations de l’espace, pour l’horloge et les déclencheurs d’état ; illisibles : une ligne au journal
/// technique, et rien ne part.
pub(super) fn listed(state: &AppState, space: &str) -> Option<Vec<Automation>> {
    let all = lock_db(state).and_then(|db| load_all(&db, space));
    let new = new_outage(space, all.is_err());
    all.map_err(|error| {
        if new {
            log::warn!("automatisations illisibles, aucune ne part : {}", error.message);
        }
    })
    .ok()
}

/// `tick_at` à une heure locale : l’horloge des essais.
#[cfg(test)]
pub fn tick(state: &Arc<AppState>, now: NaiveDateTime) -> Vec<String> {
    let instant = instant::instant_in(&Local, now).unwrap_or_else(Utc::now);
    tick_at(state, now, instant)
}

/// Un réveil de la boucle : lance chaque automatisation active dont le planning prévoit la minute de `now`. Une minute
/// sautée est l’affaire de `catch_up` (A-40) ; passée Alfred fermé, elle est perdue. `instant` : l’instant
/// exact, que l’heure locale seule ne dit pas à l’heure répétée d’un retour à l’heure d’hiver.
pub(super) fn tick_at(state: &Arc<AppState>, now: NaiveDateTime, instant: DateTime<Utc>) -> Vec<String> {
    let Some(space) = state.try_space() else { return Vec::new() };
    let key = space.key();
    let Some(all) = listed(state, &key) else { return Vec::new() };
    let minute = minute_of(now);
    // A-29 : les revues par l’agent responsable partent de la même boucle, à leur heure.
    supervision::reviews(state, &space, &all, minute);
    // A-37, A-38 : les « une fois » et l’agenda, sur la même boucle.
    let mut launched = timed::advance(state, &space, &all, instant);
    for automation in all {
        let Trigger::Cron { cron } = &automation.trigger else { continue };
        if !automation.is_active() {
            continue;
        }
        let Ok(cron) = Cron::parse(cron) else { continue };
        if !cron.matches(minute) {
            continue;
        }
        // Déjà parti cette minute : au réveil précédent, ou avant un redémarrage d’Alfred.
        let fired_key = format!("{key}\u{0}{}", automation.id);
        let already = fired().lock().ok().and_then(|map| map.get(&fired_key).copied()) == Some(minute)
            || automation.last_trigger.as_deref() == Some("planning")
                && automation.last_run_at.as_deref().and_then(to_local).map(minute_of) == Some(minute);
        if already {
            continue;
        }
        if let Ok(mut map) = fired().lock() {
            map.insert(fired_key, minute);
        }
        launched.push(automation.id.clone());
        let (state, key) = (state.clone(), key.clone());
        crate::kernel::blocking::spawn(async move {
            let _ = run(&state, &key, &automation, Origin::Cron, None).await;
        });
    }
    launched
}

/// Automatisations actives déclenchées par un état : `(identifiant, { name, params, instance })`. Elles comptent comme
/// abonnées de cet état (`state_refresh.rs`).
pub fn state_watchers(state: &AppState) -> Vec<(String, Value)> {
    let Some(space) = state.try_space() else { return Vec::new() };
    let Some(all) = listed(state, &space.key()) else { return Vec::new() };
    all.into_iter()
        .filter(|automation| automation.is_active())
        .filter_map(|automation| match &automation.trigger {
            Trigger::State { state, params, instance } => {
                let mut args = json!({ "name": state, "params": if params.is_null() { json!({}) } else { params.clone() } });
                if let Some(instance) = instance {
                    args["instance"] = json!(instance);
                }
                Some((automation.id.clone(), args))
            }
            _ => None,
        })
        .collect()
}

/// Un état a changé (`states::announce`) : chaque automatisation active déclenchée par cet état, avec les mêmes
/// paramètres normalisés et le même compte, part avec `event` = `{ state, params, instance }`. Une automatisation déjà
/// en cours ne part pas une seconde fois ; les données d’exemple ne déclenchent rien.
pub fn state_changed(state: &Arc<AppState>, payload: &Value) {
    if payload.get("examples").and_then(Value::as_bool) == Some(true) {
        return;
    }
    let Some(name) = payload.get("state").and_then(Value::as_str) else { return };
    let key = payload.get("key").and_then(Value::as_str).unwrap_or_default();
    let instance = payload.get("instance").and_then(Value::as_str).unwrap_or_default();
    let Some(space) = state.try_space() else { return };
    let declared = name.split_once('/').and_then(|(module, id)| {
        space.module(module).ok().and_then(|manifest| manifest.states.iter().find(|s| s.id == id).cloned())
    });
    let Some(declared) = declared else { return };
    let space_id = space.key();
    let Some(all) = listed(state, &space_id) else { return };
    for automation in all {
        let Trigger::State { state: watched, params, instance: wanted } = &automation.trigger else { continue };
        let same_params = crate::functions::api::params_key(&declared.param_names(), params) == key;
        let same_account = wanted.as_deref().is_none_or(|wanted| wanted == instance);
        if watched != name || !same_params || !same_account || !automation.is_active() || is_running(&space_id, &automation.id) {
            continue;
        }
        let event = json!({ "state": name, "params": payload.get("params").cloned().unwrap_or_else(|| json!({})), "instance": instance });
        let (state, space_id, origin) = (state.clone(), space_id.clone(), Origin::State(name.to_string()));
        crate::kernel::blocking::spawn(async move {
            let _ = run(&state, &space_id, &automation, origin, Some(event)).await;
        });
    }
}

/// Passages prévus à cette minute (« 2026-12-23 10:05 »), pour les essais d’un autre fichier.
#[cfg(test)]
pub fn testing_tick(state: &Arc<AppState>, minute: &str) -> Vec<String> {
    tick(state, chrono::NaiveDateTime::parse_from_str(minute, "%Y-%m-%d %H:%M").unwrap())
}

/// Le filet des passages (AP-185) `after` plus tard, sur ceux de l’espace ouvert, pour les essais d’un autre fichier :
/// combien il en libère.
#[cfg(test)]
pub fn testing_reap(state: &Arc<AppState>, after: Duration) -> usize {
    let Some(space) = state.try_space() else { return 0 };
    let key = space.key();
    let buried = net::reap_where(state, crate::kernel::awake::now() + after, |passage| passage.starts_with(&key));
    buried.into_iter().map(std::thread::JoinHandle::join).count()
}

/// Lance la boucle du planning ; appelée une fois au démarrage d’Alfred, dans le runtime tokio.
pub fn start(state: Arc<AppState>) {
    // Un tour d’automatisation interrompu par la fermeture d’Alfred a pu laisser le périmètre A-15 sur une
    // conversation existante : il est retiré. Les conversations neuves (`auto-…`) le gardent.
    if let Ok(db) = state.app_db.lock() {
        let _ = crate::kernel::app_db::drop_leftover_agent_scopes(&db);
    }
    watch_listening(state.clone());
    crate::kernel::blocking::spawn(async move {
        let mut last = Local::now();
        let mut missed = catch_up::Watch::default();
        loop {
            let now = Local::now();
            // L’horloge a sauté : le poste sort de veille. Les écoutes en pause repartent tout de suite (A-35).
            if (now - last).to_std().is_ok_and(|since| since > WAKE_EVERY * 3) {
                state.listening.wake();
                timed::wake(&state);
            }
            last = now;
            // AP-185 : avant tout le reste, les passages qui n’avancent plus rendent leur place.
            net::reap(&state, crate::kernel::awake::now());
            tick_at(&state, now.naive_local(), now.with_timezone(&Utc));
            // A-40 : les heures sautées pendant une veille partent une fois, après un vrai réveil.
            missed.turn(&state, now.with_timezone(&Utc), crate::kernel::awake::now(), &Local);
            // Rattrapage : une écoute finie par surprise repart.
            state.listening.changed();
            tokio::time::sleep(WAKE_EVERY).await;
        }
    });
}

/// Tient les écoutes en accord avec les automatisations et l’espace ouvert.
pub(super) fn watch_listening(state: Arc<AppState>) {
    crate::kernel::blocking::spawn(async move {
        loop {
            state.listening.wait().await;
            listening::sync(&state);
        }
    });
}

/// Alfred se ferme : les écoutes s’arrêtent, avec le programme qui attend.
pub fn shutdown(state: &AppState) {
    state.listening.close(state);
}
