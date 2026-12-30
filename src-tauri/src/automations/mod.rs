//! Automatisations : l’utilisateur fait exécuter une action sans la lancer lui-même. Un déclencheur (un planning
//! cron, un appel HTTP local, un script) lance une action : des fonctions dans l’ordre (étapes déterministes, avec
//! des conditions simples), un script (une fonction de module qui enchaîne les autres), ou une conversation avec
//! l’agent. L’historique de chaque passage, et de chaque étape, va au Journal. Les choix sont expliqués dans
//! `docs/automatisations.md`.
//!
//! Une automatisation appartient au poste : elle est rangée dans la base d’Alfred, jamais dans le dossier de
//! l’espace, qui est versionné et que l’agent écrit. Créée ou modifiée, par l’utilisateur ou par un agent, elle est active tout
//! de suite, dans tout mode ; un script modifié ne la met pas en attente (validation retirée le 2026-12-22,
//! `docs/garde-fous.md`). Rien ne tourne quand Alfred est fermé ; une heure passée en veille est rattrapée (A-40).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, RawQuery, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Json;
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone, Timelike, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::error::{arg, opt_arg, AppError, AppResult};
use crate::permissions::Subject;
use crate::space::{valid_id, Space};
use crate::state::AppState;

mod supervision;
pub use supervision::{apply_correction, reports_for_agent, unseen_failures};

mod launch;

mod listening;
pub use listening::Listening;
pub mod handover;

mod timed;

/// Le rattrapage d’un planning au réveil (A-40).
mod catch_up;

/// Le filet des passages qui n’avancent plus (AP-185).
mod net;

mod cron;
use self::cron::*;

mod definition;
use self::definition::*;

mod store;
use self::store::*;
pub use self::store::agent_automations;
pub(crate) use self::store::slug;

mod context;
use self::context::*;

mod check;
use self::check::*;

mod execution;
use self::execution::*;
pub use self::execution::name_of;
pub use self::execution::running_ids;
pub use self::execution::reviewed;

/// Réveil de la boucle du planning : un passage part au plus 15 secondes après sa minute.
const WAKE_EVERY: Duration = Duration::from_secs(15);
/// Taille maximale du corps d’un appel HTTP.
const BODY_LIMIT: usize = 2 * 1024 * 1024;
/// Au-delà, l’appelant HTTP reçoit 202 et la fonction continue (comme les webhooks des modules).
const SYNC_WAIT: Duration = if cfg!(test) { Duration::from_millis(400) } else { Duration::from_secs(25) };
/// Sortie gardée au Journal pour un passage, en caractères.
const OUTPUT_KEPT: usize = 4000;
/// Clé de l’entrée réservée à ce que le déclencheur apporte (corps d’un appel HTTP, données d’un script).
pub const EVENT_KEY: &str = "event";

/// Minute du dernier départ du planning, par automatisation : une minute ne part qu’une fois.
fn fired() -> &'static Mutex<HashMap<String, NaiveDateTime>> {
    static FIRED: OnceLock<Mutex<HashMap<String, NaiveDateTime>>> = OnceLock::new();
    FIRED.get_or_init(|| Mutex::new(HashMap::new()))
}

/// `tick_at` à une heure locale : l’horloge des essais.
#[cfg(test)]
pub fn tick(state: &Arc<AppState>, now: NaiveDateTime) -> Vec<String> {
    let instant = timed::instant_in(&Local, now).unwrap_or_else(Utc::now);
    tick_at(state, now, instant)
}

/// Un réveil de la boucle : lance chaque automatisation active dont le planning prévoit la minute de `now`. Une minute
/// sautée est l’affaire de `catch_up` (A-40) ; passée Alfred fermé, elle est perdue. `instant` : l’instant
/// exact, que l’heure locale seule ne dit pas à l’heure répétée d’un retour à l’heure d’hiver.
fn tick_at(state: &Arc<AppState>, now: NaiveDateTime, instant: DateTime<Utc>) -> Vec<String> {
    let Some(space) = state.try_space() else { return Vec::new() };
    let key = space_key(&space);
    let Ok(all) = lock_db(state).and_then(|db| load_all(&db, &key)) else { return Vec::new() };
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
        crate::blocking::spawn(async move {
            let _ = run(&state, &key, &automation, Origin::Cron, None).await;
        });
    }
    launched
}

/// Automatisations actives déclenchées par un état : `(identifiant, { name, params, instance })`. Elles comptent comme
/// abonnées de cet état (`state_refresh.rs`).
pub fn state_watchers(state: &AppState) -> Vec<(String, Value)> {
    let Some(space) = state.try_space() else { return Vec::new() };
    let Ok(all) = lock_db(state).and_then(|db| load_all(&db, &space_key(&space))) else { return Vec::new() };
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
    let space_id = space_key(&space);
    let Ok(all) = lock_db(state).and_then(|db| load_all(&db, &space_id)) else { return };
    for automation in all {
        let Trigger::State { state: watched, params, instance: wanted } = &automation.trigger else { continue };
        let same_params = crate::states::params_key(&declared, params) == key;
        let same_account = wanted.as_deref().is_none_or(|wanted| wanted == instance);
        if watched != name || !same_params || !same_account || !automation.is_active() || is_running(&space_id, &automation.id) {
            continue;
        }
        let event = json!({ "state": name, "params": payload.get("params").cloned().unwrap_or_else(|| json!({})), "instance": instance });
        let (state, space_id, origin) = (state.clone(), space_id.clone(), Origin::State(name.to_string()));
        crate::blocking::spawn(async move {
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
    let key = space_key(&space);
    let buried = net::reap_where(state, crate::awake::now() + after, |passage| passage.starts_with(&key));
    buried.into_iter().map(std::thread::JoinHandle::join).count()
}

/// Lance la boucle du planning ; appelée une fois au démarrage d’Alfred, dans le runtime tokio.
pub fn start(state: Arc<AppState>) {
    // Un tour d’automatisation interrompu par la fermeture d’Alfred a pu laisser le périmètre A-15 sur une
    // conversation existante : il est retiré. Les conversations neuves (`auto-…`) le gardent.
    if let Ok(db) = state.app_db.lock() {
        let _ = db.execute(
            "DELETE FROM agent_scopes WHERE module LIKE 'automatisation:%' AND conversation NOT LIKE 'auto-%'",
            [],
        );
    }
    watch_listening(state.clone());
    crate::blocking::spawn(async move {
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
            net::reap(&state, crate::awake::now());
            tick_at(&state, now.naive_local(), now.with_timezone(&Utc));
            // A-40 : les heures sautées pendant une veille partent une fois, après un vrai réveil.
            missed.turn(&state, now.with_timezone(&Utc), crate::awake::now(), &Local);
            // Rattrapage : une écoute finie par surprise repart.
            state.listening.changed();
            tokio::time::sleep(WAKE_EVERY).await;
        }
    });
}

/// Tient les écoutes en accord avec les automatisations et l’espace ouvert.
fn watch_listening(state: Arc<AppState>) {
    crate::blocking::spawn(async move {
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

// ---------------------------------------------------------------------------------------------------------------
// Appel HTTP local
// ---------------------------------------------------------------------------------------------------------------

/// Route HTTP locale des automatisations déclenchées par appel.
pub fn routes() -> axum::Router<Arc<AppState>> {
    axum::Router::new()
        .route("/automations/{id}", get(receive).post(receive))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
}

fn reply(status: StatusCode, body: Value) -> Response {
    (status, Json(body)).into_response()
}

fn url_of(state: &AppState, id: &str) -> Option<String> {
    state.server().ok().map(|server| format!("http://127.0.0.1:{}/automations/{id}", server.port))
}

async fn receive(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    method: Method,
    RawQuery(raw_query): RawQuery,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let unknown = || reply(StatusCode::NOT_FOUND, json!({ "error": "Automatisation inconnue." }));
    // Espace fermé, automatisation absente ou lancée autrement : 404, sans distinguer les cas.
    let Some(space) = state.try_space() else { return unknown() };
    if !valid_id(&id) {
        return unknown();
    }
    let key = space_key(&space);
    let Some(automation) = crate::blocking::run(|| lock_db(&state).ok().and_then(|db| load(&db, &key, &id).ok().flatten())) else {
        return unknown();
    };
    if automation.trigger != Trigger::Webhook {
        return unknown();
    }
    let query: Vec<(String, String)> = raw_query
        .as_deref()
        .map(|raw| url::form_urlencoded::parse(raw.as_bytes()).into_owned().collect())
        .unwrap_or_default();
    let proven = automation
        .secret
        .as_deref()
        .is_some_and(|secret| crate::webhooks::verified(secret, &headers, &query, &body));
    if !proven {
        let _ = refuse(&state, &id, &Origin::Http, crate::i18n::fr("preuve du secret absente ou invalide"));
        return reply(StatusCode::UNAUTHORIZED, json!({ "error": "Non autorisé." }));
    }
    if let Some(reason) = launch::legacy_reason(&automation) {
        let _ = refuse(&state, &id, &Origin::Http, reason.trim_end_matches('.'));
        return reply(StatusCode::FORBIDDEN, json!({ "error": reason }));
    }
    if !automation.is_active() {
        let _ = refuse(&state, &id, &Origin::Http, crate::i18n::fr("elle est en pause"));
        return reply(StatusCode::FORBIDDEN, json!({ "error": "Automatisation inactive." }));
    }
    if is_running(&key, &id) {
        let _ = refuse(&state, &id, &Origin::Http, crate::i18n::fr("le passage précédent n’est pas fini"));
        return reply(StatusCode::CONFLICT, json!({ "error": "Passage précédent en cours." }));
    }
    let event = crate::webhooks::input_of(&method, &headers, &query, &body);
    // L’action tourne dans sa propre tâche : si l’appelant n’attend plus, elle continue et se journalise seule.
    let task = crate::blocking::spawn({
        let state = state.clone();
        async move { run(&state, &key, &automation, Origin::Http, Some(event)).await }
    });
    match tokio::time::timeout(SYNC_WAIT, task).await {
        Ok(Ok(Ok(output))) => reply(StatusCode::OK, output),
        Ok(Ok(Err(_))) | Ok(Err(_)) => {
            reply(StatusCode::INTERNAL_SERVER_ERROR, json!({ "error": "L’action de l’automatisation a échoué." }))
        }
        Err(_) => reply(StatusCode::ACCEPTED, json!({ "accepted": true })),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Commandes
// ---------------------------------------------------------------------------------------------------------------

/// État lisible : `active`, `paused`, `invalid`.
fn status_of(state: &AppState, space: &Space, automation: &Automation) -> (&'static str, Option<String>) {
    let legacy = launch::legacy_reason(automation).map(str::to_string);
    let problem = legacy.or_else(|| check(space, automation).err().map(|error| error.message)).or_else(|| {
        let db = lock_db(state).ok()?;
        page_problem(&db, space, automation)
    });
    let status = if automation.done_at.is_some() {
        "done"
    } else if problem.is_some() {
        "invalid"
    } else if automation.enabled {
        "active"
    } else {
        "paused"
    };
    (status, problem)
}

fn script_file(space: &Space, automation: &Automation) -> Option<String> {
    let Action::Script { function, .. } = &automation.action else { return None };
    if crate::agent_scripts::parse(function).is_some() {
        return crate::agent_scripts::file(space, function).ok().map(|file| file.to_string_lossy().to_string());
    }
    let (module, name) = function.split_once('/')?;
    Some(space.function_file(module, name).to_string_lossy().to_string())
}

fn describe(state: &AppState, space: &Space, automation: &Automation, now: NaiveDateTime, owners: &supervision::Owners) -> Value {
    let key = space_key(space);
    let (status, problem) = status_of(state, space, automation);
    let listening = state.listening.of(&key, &automation.id);
    // Une écoute attend presque toujours : elle ne « travaille » que si un agent y est lancé.
    let working = passage(&key, &automation.id)
        .is_some_and(|passage| listening.is_none() || passage.conversation.lock().is_ok_and(|conversation| conversation.is_some()));
    let next = match &automation.trigger {
        Trigger::Cron { cron } if status == "active" => {
            Cron::parse(cron).ok().and_then(|cron| cron.next_after(now)).and_then(to_iso)
        }
        _ => None,
    };
    let ahead = ahead_of(state, &key, automation, status);
    let next = next.or_else(|| ahead.next.map(timed::iso));
    json!({
        "id": automation.id,
        "name": automation.name,
        "action": automation.action,
        "summary": crate::i18n::tr(&automation.action.label()),
        "trigger": automation.trigger,
        "enabled": automation.enabled,
        "status": status,
        "problem": problem.as_deref().map(crate::i18n::translate),
        "createdBy": automation.created_by,
        "createdAt": automation.created_at,
        // Ancienne forme (A-36) : elle ne part plus, par aucun déclencheur.
        "stopped": launch::legacy_reason(automation).is_some(),
        "running": working,
        // En continu (A-35) : depuis quand l’écoute marche ; rien si elle est en pause ou en panne.
        "listeningSince": listening.flatten(),
        "lastRunAt": automation.last_run_at,
        // « En cours » sans passage : Alfred s’est fermé pendant qu’il tournait. Rien ne tourne plus (AP-66).
        "lastStatus": automation.last_status.as_deref().map(|last| if last == "running" && !is_running(&key, &automation.id) { "stopped" } else { last }),
        "lastError": automation.last_error.as_deref().map(crate::i18n::translate),
        "lastTrigger": automation.last_trigger.as_deref().map(crate::i18n::translate),
        "lastConversation": automation.last_conversation,
        "nextRunAt": next,
        "nextEvent": ahead.event,
        "sourceError": ahead.source_error.as_deref().map(crate::i18n::translate),
        "doneAt": automation.done_at,
        "doneStatus": done_status(&key, automation),
        "scriptFile": script_file(space, automation),
        "url": (automation.trigger == Trigger::Webhook).then(|| url_of(state, &automation.id)).flatten(),
        // A-27 : le responsable en vigueur (donné, sinon l’agent lancé, sinon Alfred), et celui choisi s’il l’est.
        "owner": supervision::owner_of(automation, owners),
        "ownerSet": automation.owner,
        "supervision": automation.supervision,
        "unseenFailure": automation.unseen_failure,
    })
}

/// Le prochain départ d’un « une fois » ou d’un agenda, lu dans la base seule.
fn ahead_of(state: &AppState, key: &str, automation: &Automation, status: &str) -> timed::Ahead {
    if !matches!(automation.trigger, Trigger::Once { .. } | Trigger::Calendar(_)) || status == "invalid" {
        return timed::Ahead::default();
    }
    lock_db(state).map(|db| timed::ahead(&db, key, automation, Utc::now())).unwrap_or_default()
}

/// L’issue d’une « faite » ; « en cours » sans passage : Alfred s’est fermé pendant qu’elle tournait.
fn done_status<'a>(key: &str, automation: &'a Automation) -> Option<&'a str> {
    automation.done_status.as_deref().map(|done| if done == "running" && !is_running(key, &automation.id) { "stopped" } else { done })
}

/// Fonctions que peut viser une automatisation, par module, avec les comptes des clients qu’elles utilisent.
async fn catalog(state: &Arc<AppState>, space: &Space) -> Vec<Value> {
    let mut items = Vec::new();
    for module in space.module_ids() {
        let Ok(manifest) = space.module(&module) else { continue };
        for function in &manifest.functions {
            let needs: Vec<String> = if function.uses.clients.is_empty() {
                manifest.clients.iter().map(|need| need.id.clone()).collect()
            } else {
                function.uses.clients.clone()
            };
            let mut instances = Vec::new();
            for need in needs {
                let subject = Subject {
                    kind: "function".into(),
                    module: module.clone(),
                    reference: format!("{module}/{}", function.id),
                    instance: None,
                    accounts: Default::default(),
                    examples: false,
                };
                let args = json!({ "subject": subject, "client": need });
                let Some(Ok(Value::Array(found))) =
                    Box::pin(crate::clients::handle(state, "frame.clients.instances", &args)).await
                else {
                    continue;
                };
                for instance in found {
                    instances.push(json!({ "client": need, "id": instance["id"], "label": instance["label"] }));
                }
            }
            items.push(json!({
                "reference": format!("{module}/{}", function.id),
                "module": module,
                "moduleName": manifest.name,
                "id": function.id,
                "description": function.description,
                "runtime": function.runtime,
                "instances": instances,
            }));
        }
    }
    items.extend(crate::agent_scripts::catalog(state, space));
    items
}

/// Définition lue dans les arguments d’une commande ou d’un outil de l’agent. `action` donne l’action ; à défaut,
/// `function` (avec `input` et `instance`) est une seule étape.
fn from_args(args: &Value, previous: Option<&Automation>, created_by: &str, taken: &[String]) -> AppResult<Automation> {
    let name: String = opt_arg::<String>(args, "name")?
        .or_else(|| previous.map(|previous| previous.name.clone()))
        .unwrap_or_default()
        .trim()
        .to_string();
    let id = match (opt_arg::<String>(args, "id")?, previous) {
        (Some(id), _) => id,
        (None, Some(previous)) => previous.id.clone(),
        (None, None) => {
            let base = slug(&name);
            let mut id = base.clone();
            let mut n = 2;
            while taken.contains(&id) {
                id = format!("{base}-{n}");
                n += 1;
            }
            id
        }
    };
    let trigger: Trigger = match args.get("trigger") {
        Some(value) if !value.is_null() => serde_json::from_value(value.clone()).map_err(|_| {
            AppError::new("Déclencheur invalide : { \"kind\": \"cron\", \"cron\": \"0 8 * * 1-5\" }, { \"kind\": \"once\", \"at\": \"2027-01-05T09:50\" }, { \"kind\": \"calendar\", \"source\": \"<agent>/scripts/agenda.ts\", \"minutes\": -10 }, { \"kind\": \"webhook\" }, { \"kind\": \"script\" }, { \"kind\": \"continuous\" } ou { \"kind\": \"state\", \"state\": \"module/etat\", \"params\": {} }.")
        })?,
        _ => previous.map(|previous| previous.trigger.clone()).ok_or_else(|| AppError::new("Déclencheur absent."))?,
    };
    let action = match (args.get("action").filter(|value| !value.is_null()), opt_arg::<String>(args, "function")?) {
        (Some(value), _) => serde_json::from_value::<Action>(value.clone()).map_err(|error| {
            AppError::new(format!(
                "Action invalide ({error}) : {{ \"kind\": \"steps\", \"steps\": [{{ \"function\": \"module/fonction\", \"input\": {{}} }}] }} ou {{ \"kind\": \"script\", \"function\": \"module/fonction\" ou \"scripts/<nom>.ts\" }}."
            ))
        })?,
        (None, Some(function)) => {
            // Forme courte : une fonction. Une entrée ou un compte omis gardent ceux de l’étape unique d’avant.
            let before = match previous.map(|previous| &previous.action) {
                Some(Action::Steps { steps }) if steps.len() == 1 => Some(&steps[0]),
                _ => None,
            };
            let input = match args.get("input") {
                Some(Value::Null) | None => before.map(|step| step.input.clone()).unwrap_or_else(empty_object),
                Some(value) => value.clone(),
            };
            let instance = match args.get("instance") {
                None => before.and_then(|step| step.instance.clone()),
                Some(Value::Null) => None,
                Some(_) => opt_arg::<String>(args, "instance")?.filter(|value| !value.is_empty()),
            };
            Action::Steps { steps: vec![Step::function(function, input, instance)] }
        }
        (None, None) => {
            let mut action = previous.map(|previous| previous.action.clone()).ok_or_else(|| AppError::new("Action absente."))?;
            // Une entrée seule modifie l’étape unique.
            if let (Some(input), Action::Steps { steps }) = (args.get("input").filter(|v| !v.is_null()), &mut action) {
                if let [step] = steps.as_mut_slice() {
                    step.input = input.clone();
                }
            }
            action
        }
    };
    // A-27 : responsable donné ou gardé ; vide ou « alfred » : celui que l’action lance, sinon Alfred.
    let owner = match args.get("owner") {
        None => previous.and_then(|previous| previous.owner.clone()),
        Some(Value::Null) => None,
        Some(_) => opt_arg::<String>(args, "owner")?
            .map(|owner| owner.trim().to_string())
            .filter(|owner| !owner.is_empty() && owner != crate::agent_roster::ALFRED),
    };
    let supervision: Supervision = match args.get("supervision") {
        None | Some(Value::Null) => previous.map(|previous| previous.supervision.clone()).unwrap_or_default(),
        Some(value) => serde_json::from_value(value.clone()).map_err(|_| {
            AppError::new("Supervision invalide : { \"exceptions\": true, \"exceptionIf\": \"$steps.2.confidence < 0.7\", \"review\": \"never\" | \"daily\" | \"weekly\", \"notify\": false }.")
        })?,
    };
    let mut secret = previous.and_then(|previous| previous.secret.clone());
    if trigger == Trigger::Webhook && secret.is_none() {
        secret = Some(generate_secret());
    }
    if trigger != Trigger::Webhook {
        secret = None;
    }
    Ok(Automation {
        id,
        name,
        action,
        trigger,
        enabled: previous.is_some_and(|previous| previous.enabled),
        validated: previous.and_then(|previous| previous.validated.clone()),
        created_by: previous.map(|previous| previous.created_by.clone()).unwrap_or_else(|| created_by.to_string()),
        created_at: previous.map(|previous| previous.created_at.clone()).unwrap_or_else(crate::app_db::now),
        secret,
        last_run_at: None,
        last_status: None,
        last_error: None,
        last_trigger: None,
        last_conversation: None,
        owner,
        supervision: Supervision { exception_if: supervision.exception_if.map(|text| text.trim().to_string()).filter(|text| !text.is_empty()), ..supervision },
        unseen_failure: previous.is_some_and(|previous| previous.unseen_failure),
        last_review: previous.and_then(|previous| previous.last_review.clone()),
        done_at: previous.and_then(|previous| previous.done_at.clone()),
        done_status: previous.and_then(|previous| previous.done_status.clone()),
        armed_at: previous.and_then(|previous| previous.armed_at.clone()),
        target: previous.and_then(|previous| previous.target.clone()),
    })
}

/// Déclencheur daté : ce qui change à l’enregistrement. Rend vrai si le déclencheur est neuf : un « une fois » passé
/// est alors une erreur, et une « faite » redevient active.
fn timing(automation: &mut Automation, previous: Option<&Automation>, space: &Space, caller: Option<&str>) -> AppResult<bool> {
    automation.trigger.settle(space, caller)?;
    let fresh = previous.is_none_or(|previous| previous.trigger != automation.trigger);
    if let Trigger::Once { at, .. } = &automation.trigger {
        if fresh && timed::parse_instant(at).is_some_and(|at| at <= Utc::now()) {
            return Err(AppError::new(TIME_PASSED));
        }
    }
    if fresh {
        automation.done_at = None;
        automation.done_status = None;
    }
    Ok(fresh)
}

/// « Reprendre » un « une fois » dont l’heure est passée ne le lance pas.
fn resumable(automation: &Automation) -> AppResult<()> {
    match &automation.trigger {
        Trigger::Once { at, .. } if timed::parse_instant(at).is_some_and(|at| at <= Utc::now()) => Err(AppError::new(TIME_PASSED)),
        _ => Ok(()),
    }
}

/// Conversion d’une ancienne forme (A-36) : son responsable reste, même s’il se déduisait de l’agent qu’elle lançait.
fn keep_owner(args: &Value, previous: Option<&Automation>, automation: &mut Automation, owners: &supervision::Owners) {
    let Some(previous) = previous.filter(|previous| launch::legacy_reason(previous).is_some()) else { return };
    if args.get("owner").is_none_or(Value::is_null) && previous.owner.is_none() {
        automation.owner = Some(supervision::owner_of(previous, owners));
    }
}

/// Création ou modification par l’utilisateur (page Automatisations) : son geste vaut validation.
fn save(state: &AppState, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    let key = space_key(&space);
    let owners = supervision::trigger_owners(state);
    let db = lock_db(state)?;
    let previous = match opt_arg::<String>(args, "id")? {
        Some(id) => load(&db, &key, &id)?,
        None => None,
    };
    let taken: Vec<String> = load_all(&db, &key)?.into_iter().map(|automation| automation.id).collect();
    let mut automation = from_args(args, previous.as_ref(), "user", &taken)?;
    let fresh = timing(&mut automation, previous.as_ref(), &space, None)?;
    launch::refuse_forms(&automation, previous.as_ref())?;
    keep_owner(args, previous.as_ref(), &mut automation, &owners);
    check(&space, &automation)?;
    if let Some(problem) = page_problem(&db, &space, &automation) {
        return Err(AppError::new(problem));
    }
    automation.validated = Some(automation.fingerprint(&space));
    automation.enabled = opt_arg::<bool>(args, "enabled")?.unwrap_or(previous.is_none() || automation.enabled);
    let resumed = automation.enabled && previous.as_ref().is_some_and(|previous| !previous.enabled);
    if resumed && !fresh {
        resumable(&automation)?;
    }
    store(&db, &key, &automation)?;
    if fresh || resumed {
        timed::arm(&db, &key, &automation.id, Utc::now(), fresh)?;
    }
    drop(db);
    state.listening.changed();
    state.emit("automations:changed", Value::Null);
    Ok(json!({ "id": automation.id }))
}

/// Création ou modification par un agent (Alfred, un agent à fiche, un worker, un passage), dans tout mode : la demande
/// vaut accord, l’automatisation est active tout de suite (2026-12-22 : « si je l’ai demandé, c’est que je la veux »,
/// `docs/garde-fous.md`). Aucune carte, aucun état « à valider ». Celle que l’utilisateur avait mise en pause y reste.
/// `caller` : l’agent qui la crée ; « scripts/<nom>.ts » est son script gardé (AP-97).
pub fn save_from(state: &AppState, caller: &str, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    let key = space_key(&space);
    let owners = supervision::trigger_owners(state);
    let db = lock_db(state)?;
    let id: Option<String> = opt_arg(args, "id")?;
    let previous = match &id {
        Some(id) => load(&db, &key, id)?,
        None => None,
    };
    let taken: Vec<String> = load_all(&db, &key)?.into_iter().map(|automation| automation.id).collect();
    let mut automation = from_args(args, previous.as_ref(), "agent", &taken)?;
    automation.action.qualify_scripts(&space, caller);
    let fresh = timing(&mut automation, previous.as_ref(), &space, Some(caller))?;
    launch::refuse_forms(&automation, previous.as_ref())?;
    keep_owner(args, previous.as_ref(), &mut automation, &owners);
    check(&space, &automation)?;
    if let Some(problem) = page_problem(&db, &space, &automation) {
        return Err(AppError::new(problem));
    }
    let print = automation.fingerprint(&space);
    let unchanged = previous.as_ref().is_some_and(|previous| previous.fingerprint(&space) == print);
    let paused = previous.as_ref().is_some_and(|previous| !previous.enabled && previous.validated.is_some());
    automation.validated = Some(print);
    automation.enabled = !paused;
    store(&db, &key, &automation)?;
    if fresh || (automation.enabled && previous.as_ref().is_some_and(|previous| !previous.enabled)) {
        timed::arm(&db, &key, &automation.id, Utc::now(), fresh)?;
    }
    drop(db);
    state.listening.changed();
    let (status, problem) = if unchanged { ("unchanged", None) } else { status_of(state, &space, &automation) };
    if status == "active" {
        let title = crate::i18n::fr(format!("Automatisation « {} » active, à votre demande", automation.name));
        crate::functions::journal(state, "agent", &format!("automation:{}", automation.id), true, None, &title, None);
        state.emit(
            "agent:notice",
            json!({ "title": crate::i18n::tr(&title), "description": crate::i18n::tr("Elle se change ou se met en pause dans la page Activité.") }),
        );
    }
    state.emit("automations:changed", Value::Null);
    let mixed = match &automation.action {
        Action::Steps { steps } => steps.iter().enumerate().find_map(|(index, step)| Some((index + 1, mixed_text(&step.input)?))),
        _ => None,
    };
    let hint = mixed.map(|(step, text)| {
        format!("Étape {step} : « {text} » part tel quel, la référence n’y est pas remplacée. Une référence est tout le texte : la fonction d’avant compose le message et le rend (`return {{ message }}`), et l’étape écrit `\"$prev.message\"`.")
    });
    let empty = automation.action.empty_scripts(&space);
    let empty = (!empty.is_empty())
        .then(|| format!("Sans aucun code, seulement des commentaires : {}. Le passage réussira sans rien faire. Écris le code entier, puis essaie-le par `alfred run`.", empty.join(", ")));
    let listening = listening::hint(&space, &automation).filter(|_| empty.is_none());
    let hint = Some([hint, empty, listening].into_iter().flatten().collect::<Vec<_>>().join(" ")).filter(|hint| !hint.is_empty());
    Ok(json!({
        "id": automation.id,
        "status": status,
        "problem": problem,
        "hint": hint,
        "next": match status {
            "active" => "Elle est active. Dis en une phrase ce qu’elle fait et quand ; rien ne tourne quand Alfred est fermé.",
            "paused" => "Modification enregistrée. L’utilisateur l’avait mise en pause : elle y reste, il la relance dans la page Activité.",
            "invalid" => "Enregistrée, mais elle ne peut pas encore tourner : `problem` dit pourquoi. Corrige-le, puis dis-le en une phrase.",
            _ => "Rien n’a changé : l’automatisation garde son état.",
        },
    }))
}

/// Création ou modification par un agent, pour les tests.
#[cfg(test)]
pub fn agent_save(state: &AppState, args: &Value) -> AppResult<Value> {
    save_from(state, crate::agent_roster::ALFRED, args)
}

/// Retrait par l’agent, quel que soit son auteur (AP-101) ; le Journal garde ce qu’elle faisait.
pub fn agent_remove(state: &AppState, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    let key = space_key(&space);
    let id: String = arg(args, "id")?;
    let db = lock_db(state)?;
    let automation = existing(&db, &key, &id)?;
    db.execute("DELETE FROM automations WHERE space = ?1 AND id = ?2", params![key, id])?;
    timed::forget(&db, &key, &id)?;
    drop(db);
    state.listening.changed();
    let title = crate::i18n::fr(format!("Automatisation « {} » supprimée par un agent", automation.name));
    let before = json!({ "action": automation.action, "trigger": automation.trigger });
    crate::functions::journal(state, "agent", &format!("automation:{id}"), true, None, &title, Some(&json!({ "before": before })));
    state.emit("automations:changed", Value::Null);
    Ok(json!({ "removed": id }))
}

/// Liste d’un agent : les automatisations dont il répond (A-38), ou toutes avec `all`. Builder ne répond d’aucune : il les
/// voit toutes, comme une commande sans conversation d’agent.
pub fn agent_list_of(state: &AppState, conversation: &str, args: &Value) -> AppResult<Value> {
    let listed = agent_list(state)?;
    let caller = crate::agent_roster::agent_of(state, conversation);
    if opt_arg::<bool>(args, "all")?.unwrap_or(false) || caller == crate::agent_roster::BUILDER {
        return Ok(listed);
    }
    let Value::Array(all) = listed else { return Ok(listed) };
    Ok(Value::Array(all.into_iter().filter(|line| line["owner"] == caller.as_str()).collect()))
}

/// Liste pour l’agent : sans secret, sans adresse à appeler lui-même.
pub fn agent_list(state: &AppState) -> AppResult<Value> {
    let space = state.space()?;
    let key = space_key(&space);
    let owners = supervision::trigger_owners(state);
    let all = load_all(&*lock_db(state)?, &key)?;
    Ok(Value::Array(
        all.iter()
            .map(|automation| {
                let (status, problem) = status_of(state, &space, automation);
                let ahead = ahead_of(state, &key, automation, status);
                let hint = launch::legacy_reason(automation).map(|_| {
                    format!("À convertir par `create_automation` avec `id` « {} » : action `script` (ou `steps` de fonctions). La consigne et l’agent de `action` passent dans `launch` : {}. Ne redonne ni `trigger`, ni `name`, ni `supervision` : ils restent. `scripts/x.ts` désigne ton carnet ; le script d’un autre agent : `<agent>/scripts/x.ts`.", automation.id, launch::FORM)
                });
                json!({
                    "id": automation.id,
                    "name": automation.name,
                    "action": automation.action,
                    "trigger": automation.trigger,
                    "status": status,
                    "problem": problem,
                    "hint": hint,
                    "createdBy": automation.created_by,
                    "listeningSince": state.listening.of(&key, &automation.id).flatten(),
                    "nextRunAt": ahead.next.map(timed::iso).or_else(|| match &automation.trigger {
                        Trigger::Cron { cron } if status == "active" => Cron::parse(cron).ok().and_then(|cron| cron.next_after(Local::now().naive_local())).and_then(to_iso),
                        _ => None,
                    }),
                    "nextEvent": ahead.event,
                    "sourceError": ahead.source_error,
                    "doneAt": automation.done_at,
                    "doneStatus": done_status(&key, automation),
                    "lastRunAt": automation.last_run_at,
                    "lastStatus": automation.last_status,
                    "lastError": automation.last_error,
                    "lastConversation": automation.last_conversation,
                    "owner": supervision::owner_of(automation, &owners),
                    "supervision": automation.supervision,
                })
            })
            .collect(),
    ))
}

/// Ancienne forme (A-36) : à l’arrivée de cette version, une seule notification par espace dit lesquelles sont
/// arrêtées. Demandée par l’interface quand elle peut la montrer ; rendue une fois, puis plus jamais.
fn stopped_notice(state: &Arc<AppState>) -> AppResult<Value> {
    let space = state.space()?;
    let key = space_key(&space);
    let flag = format!("automations.stoppedNotice:{key}");
    let names: Vec<String> = {
        let db = lock_db(state)?;
        if crate::app_db::get_setting(&db, &flag)?.is_some() {
            return Ok(Value::Null);
        }
        let names: Vec<String> = load_all(&db, &key)?
            .into_iter()
            .filter(|automation| automation.enabled && launch::legacy_reason(automation).is_some())
            .map(|automation| automation.name)
            .collect();
        if names.is_empty() {
            return Ok(Value::Null);
        }
        crate::app_db::set_setting(&db, &flag, &json!(true))?;
        names
    };
    let listed = names.join(", ");
    let (title, body) = if names.len() == 1 {
        (
            crate::i18n::fr("1 automatisation arrêtée").to_string(),
            crate::i18n::fr(format!("Elle lançait un agent directement : {listed}. Rien n’est effacé. Alfred peut la convertir en script.")),
        )
    } else {
        (
            crate::i18n::fr(format!("{} automatisations arrêtées", names.len())),
            crate::i18n::fr(format!("Elles lançaient un agent directement : {listed}. Rien n’est effacé. Alfred peut les convertir en scripts.")),
        )
    };
    crate::pill::tell::tell(
        state,
        crate::pill::tell::Told {
            agent: crate::agent_roster::ALFRED,
            title: &crate::i18n::translate(&title),
            body: Some(&crate::i18n::translate(&body)),
            failed: true,
            ..Default::default()
        },
    );
    Ok(json!({ "names": names }))
}

/// Module local qui range les scripts créés depuis la page.
pub const SCRIPTS_MODULE: &str = "automatisations";

/// Crée un script vide (une fonction du module `automatisations`, créé au besoin) et rend sa référence et son
/// fichier. Le fichier n’est jamais écrasé.
async fn new_script(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    let name: String = arg(args, "name")?;
    let runtime: String = opt_arg(args, "runtime")?.unwrap_or_else(|| "python".into());
    if !matches!(runtime.as_str(), "python" | "ts") {
        return Err(AppError::new("Un script s’écrit en Python ou en TypeScript."));
    }
    if space.module(SCRIPTS_MODULE).is_err() {
        space.write_module(&crate::space::ModuleManifest {
            id: SCRIPTS_MODULE.into(),
            name: "Automatisations".into(),
            ..Default::default()
        })?;
    }
    let manifest = space.module(SCRIPTS_MODULE)?;
    let base = slug(&name).replace("automatisation", "script");
    let mut id = base.clone();
    let mut n = 2;
    while manifest.functions.iter().any(|declared| declared.id == id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    let declared = crate::functions::handle(
        state,
        "functions.declare",
        &json!({
            "module": SCRIPTS_MODULE,
            "id": id,
            "description": format!("Script de l’automatisation « {name} »."),
            "runtime": runtime,
        }),
    )
    .await
    .unwrap_or_else(|| Err(AppError::new("Déclaration de fonction indisponible.")))?;
    let file = std::path::PathBuf::from(declared["file"].as_str().unwrap_or_default());
    if !file.exists() {
        let template = if runtime == "python" {
            format!(
                "# Script de l’automatisation « {name} » : il enchaîne des fonctions de l’espace.\n\
# Entrée : l’objet JSON lu sur stdin ; entree[\"event\"] porte ce qu’apporte le déclencheur.\n\
# Sortie : un objet JSON écrit sur stdout. Alfred le relit à chaque passage.\n\
import json\nimport sys\n\nimport alfred\n\nentree = json.load(sys.stdin)\n\
# resultat = alfred.functions.call(\"module/fonction\", {{\"cle\": \"valeur\"}})\n\
# if resultat.get(\"total\", 0) > 0:\n#     alfred.functions.call(\"module/autre\", {{\"total\": resultat[\"total\"]}})\n\
print(json.dumps({{\"ok\": True}}))\n"
            )
        } else {
            format!(
                "// Script de l’automatisation « {name} » : il enchaîne des fonctions de l’espace.\n\
// `entree.event` porte ce qu’apporte le déclencheur. Alfred le relit à chaque passage.\n\
import {{ functions }} from \"@alfred/sdk\";\n\n\
export default async function (entree: {{ event?: unknown }}) {{\n\
  // const resultat = await functions.call<{{ total: number }}>(\"module/fonction\", {{ cle: \"valeur\" }});\n\
  // if (resultat.total > 0) await functions.call(\"module/autre\", {{ total: resultat.total }});\n\
  void functions;\n  return {{ ok: true }};\n}}\n"
            )
        };
        crate::blocking::run(|| -> AppResult<()> {
            if let Some(parent) = file.parent() {
                std::fs::create_dir_all(parent)?;
            }
            Ok(std::fs::write(&file, template)?)
        })?;
    }
    state.emit("space:changed", Value::Null);
    Ok(json!({ "reference": format!("{SCRIPTS_MODULE}/{id}"), "file": file.to_string_lossy() }))
}

/// Déclenchement par un script, une fonction ou une page de l’espace (SDK `automations.trigger`).
async fn trigger_from_script(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let subject: Subject = arg(args, "subject")?;
    let id: String = arg(args, "id")?;
    let space = state.space()?;
    let key = space_key(&space);
    let automation = crate::blocking::run(|| existing(&*lock_db(state)?, &key, &id))?;
    let origin = Origin::Script(subject.reference.clone());
    if automation.trigger != Trigger::Script {
        return Err(refuse(state, &id, &origin, crate::i18n::fr("elle ne se lance pas par un script (voir son déclencheur)")));
    }
    let event = args.get("event").cloned().filter(|event| !event.is_null());
    let event = json!({ "from": subject.reference, "data": event });
    run(state, &key, &automation, origin, Some(event)).await
}

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if !command.starts_with("automations.") && command != "frame.automations.trigger" {
        return None;
    }
    let state = state.clone();
    Some(
        async move {
            let space = state.space()?;
            let key = space_key(&space);
            let id = || arg::<String>(args, "id");
            match command {
                "automations.list" => {
                    let now = Local::now().naive_local();
                    let items: Vec<Value> = crate::blocking::run(|| -> AppResult<Vec<Value>> {
                        let owners = supervision::trigger_owners(&state);
                        let all = load_all(&*lock_db(&state)?, &key)?;
                        Ok(all.iter().map(|a| describe(&state, &space, a, now, &owners)).collect())
                    })?;
                    Ok(json!({
                        "automations": items,
                        "functions": catalog(&state, &space).await,
                        "baseUrl": url_of(&state, ""),
                        "maxAgentMinutes": MAX_AGENT_MINUTES,
                    }))
                }
                "automations.save" => save(&state, args),
                "automations.setEnabled" => crate::blocking::run(|| {
                    let enabled: bool = arg(args, "enabled")?;
                    let db = lock_db(&state)?;
                    let mut automation = existing(&db, &key, &id()?)?;
                    let resumed = enabled && !automation.enabled;
                    if resumed {
                        resumable(&automation)?;
                    }
                    automation.enabled = enabled;
                    store(&db, &key, &automation)?;
                    // En pause, rien ne reste en attente ; reprise, l’agenda repart de maintenant.
                    if resumed || !enabled {
                        let armed = automation.armed_at.as_deref().and_then(timed::parse_instant).filter(|_| !enabled);
                        timed::arm(&db, &key, &automation.id, armed.unwrap_or_else(Utc::now), false)?;
                    }
                    drop(db);
                    state.listening.changed();
                    state.emit("automations:changed", Value::Null);
                    Ok(Value::Null)
                }),
                "automations.remove" => {
                    let id = id()?;
                    crate::blocking::run(|| -> AppResult<()> {
                        let db = lock_db(&state)?;
                        db.execute("DELETE FROM automations WHERE space = ?1 AND id = ?2", params![key, id])?;
                        timed::forget(&db, &key, &id)
                    })?;
                    crate::pill::closing::automation_gone(&state, &id);
                    state.listening.changed();
                    state.emit("automations:changed", Value::Null);
                    Ok(Value::Null)
                }
                "automations.stop" => {
                    let (id, aimed) = (id()?, opt_arg::<String>(args, "conversation")?);
                    // Une écoute repartirait aussitôt : « Arrêter » la met en pause. Le tour d’agent montré dans un fil
                    // s’arrête seul, l’écoute continue.
                    let paused = aimed.is_none() && crate::blocking::run(|| listening::pause(&state, &key, &id))?;
                    let stopped = stop_passage(&state, &key, &id, aimed.as_deref()).await;
                    Ok(json!({ "stopped": stopped || paused, "paused": paused }))
                }
                "automations.runNow" => {
                    let automation = crate::blocking::run(|| existing(&*lock_db(&state)?, &key, &id()?))?;
                    Ok(match run(&state, &key, &automation, Origin::Manual, None).await {
                        Ok(output) => {
                            // Arrêté : ni réussi, ni échoué (AP-81).
                            let ended = crate::blocking::run(|| existing(&*lock_db(&state)?, &key, &automation.id))?;
                            let stopped = ended.last_status.as_deref() == Some("stopped");
                            json!({ "ok": true, "output": output, "stopped": stopped })
                        }
                        Err(error) => json!({ "ok": false, "error": error.message }),
                    })
                }
                "automations.secret" => {
                    let automation = crate::blocking::run(|| existing(&*lock_db(&state)?, &key, &id()?))?;
                    let secret = automation.secret.ok_or_else(|| AppError::new("Cette automatisation n’a pas d’adresse."))?;
                    Ok(json!({ "secret": secret, "url": url_of(&state, &automation.id) }))
                }
                "automations.rotate" => crate::blocking::run(|| {
                    let db = lock_db(&state)?;
                    let mut automation = existing(&db, &key, &id()?)?;
                    if automation.trigger != Trigger::Webhook {
                        return Err(AppError::new("Cette automatisation n’a pas d’adresse."));
                    }
                    let secret = generate_secret();
                    automation.secret = Some(secret.clone());
                    store(&db, &key, &automation)?;
                    Ok(json!({ "secret": secret }))
                }),
                "automations.stoppedNotice" => crate::blocking::run(|| stopped_notice(&state)),
                "automations.report" => crate::blocking::run(|| supervision::report_for_user(&state, &space, &id()?, opt_arg(args, "report")?)),
                "automations.seen" => crate::blocking::run(|| supervision::seen(&state, &space, opt_arg::<String>(args, "owner")?.as_deref())),
                "automations.newScript" => new_script(&state, args).await,
                "automations.agentScope" => agent_scope(&state, &space, args),
                "frame.automations.trigger" => trigger_from_script(&state, args).await,
                _ => Err(AppError::new(format!("Commande inconnue : {command}"))),
            }
        }
        .await,
    )
}

#[cfg(all(test, unix))]
mod launch_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scripts::Runtime;
    use crate::space::{FunctionDecl, ModuleManifest};
    use chrono::NaiveDate;

    pub(super) fn at(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").unwrap()
    }

    #[test]
    fn cron_reads_the_five_fields() {
        let cron = Cron::parse("0 8 * * 1-5").unwrap();
        // 2026-11-23 est un lundi.
        assert!(cron.matches(at("2026-11-23 08:00")));
        assert!(!cron.matches(at("2026-11-23 08:01")));
        assert!(!cron.matches(at("2026-11-22 08:00")), "dimanche exclu");
        assert_eq!(cron.next_after(at("2026-11-27 08:00")), Some(at("2026-11-30 08:00")), "du vendredi au lundi");

        let every = Cron::parse("*/15 * * * *").unwrap();
        assert!(every.matches(at("2026-11-23 10:45")));
        assert!(!every.matches(at("2026-11-23 10:46")));
        assert_eq!(every.next_after(at("2026-11-23 10:46")), Some(at("2026-11-23 11:00")));

        let list = Cron::parse("5,35 9-17/4 1 1,7 *").unwrap();
        assert!(list.matches(at("2026-07-01 13:35")));
        assert!(!list.matches(at("2026-07-01 11:35")));
        assert_eq!(list.next_after(at("2026-07-01 17:35")), Some(at("2027-01-01 09:05")));

        // Jour du mois et jour de la semaine restreints : l’un ou l’autre.
        let either = Cron::parse("0 0 13 * 5").unwrap();
        assert!(either.matches(at("2026-11-13 00:00")), "le 13");
        assert!(either.matches(at("2026-11-20 00:00")), "un vendredi");
        assert!(!either.matches(at("2026-11-19 00:00")));

        assert!(Cron::parse("0 0 * * 7").unwrap().matches(at("2026-11-22 00:00")), "7 = dimanche");
        assert_eq!(Cron::parse("@daily").unwrap(), Cron::parse("0 0 * * *").unwrap());
        assert_eq!(Cron::parse("0 0 31 2 *").unwrap().next_after(at("2026-01-01 00:00")), None);
        for bad in ["", "* * * *", "60 * * * *", "* 24 * * *", "* * 0 * *", "*/0 * * * *", "5-1 * * * *", "a * * * *"] {
            let error = Cron::parse(bad).unwrap_err().message;
            assert!(error.contains("Planning invalide"), "{bad} : {error}");
        }
        let _ = NaiveDate::from_ymd_opt(2026, 1, 1);
    }

    #[test]
    fn slug_is_a_valid_identifier() {
        assert_eq!(slug("Relance des impayés !"), "relance-des-impayes");
        assert_eq!(slug("   "), "automatisation");
        assert!(valid_id(&slug("Été 2026 — Rapport")));
    }

    /// Espace de test : un module « outils » avec une fonction bash qui rend son entrée.
    pub(super) fn setup(dir: &std::path::Path) -> (Arc<AppState>, Space) {
        let state = AppState::new(&dir.join("data")).unwrap();
        let space = Space::open_or_create(&dir.join("espace"), Some("Test")).unwrap();
        let mut manifest = ModuleManifest { id: "outils".into(), name: "Outils".into(), ..Default::default() };
        for id in ["echo", "lent", "boum"] {
            manifest.functions.push(FunctionDecl { id: id.into(), runtime: Runtime::Bash, ..Default::default() });
        }
        space.write_module(&manifest).unwrap();
        let functions = space.module_dir("outils").join("functions");
        std::fs::create_dir_all(&functions).unwrap();
        std::fs::write(functions.join("echo.sh"), "entree=$(cat)\nprintf '{\"recu\":%s}' \"$entree\"\n").unwrap();
        std::fs::write(functions.join("lent.sh"), "cat >/dev/null\nsleep 1\necho '{\"fini\":true}'\n").unwrap();
        std::fs::write(functions.join("boum.sh"), "echo 'panne du service' >&2\nexit 3\n").unwrap();
        state.set_space(Some(space.clone()));
        (state, space)
    }

    /// Un script sans code se garde et se programme, dans les quatre langages : la réponse réussit et le dit (AP-113).
    #[test]
    fn a_script_without_code_is_kept_and_said() {
        let dir = tempfile::tempdir().unwrap();
        let (state, space) = setup(dir.path());
        let mut manifest = space.module("outils").unwrap();
        let written = [
            ("vide-ts", Runtime::Ts, "// Relève les mails.", "// Relève les mails.\nreturn 1;"),
            ("vide-sh", Runtime::Bash, "#!/bin/bash\n# Relève", "#!/bin/bash\necho '{}'"),
            ("vide-ps", Runtime::Pwsh, "<# Relève #>\r\n# les mails", "<# Relève #>\r\nWrite-Output '{}'"),
            ("vide-py", Runtime::Python, "\"\"\"Relève les mails.\"\"\"", "\"\"\"Relève les mails.\"\"\"\nprint('{}')"),
        ];
        for (id, runtime, ..) in &written {
            manifest.functions.push(FunctionDecl { id: (*id).into(), runtime: *runtime, ..Default::default() });
        }
        space.write_module(&manifest).unwrap();
        let every = |function: &str| save_from(&state, "alfred", &json!({ "name": function, "trigger": { "kind": "cron", "cron": "0 8 * * *" }, "function": function })).unwrap();
        for (id, _, empty, full) in &written {
            let (reference, file) = (format!("outils/{id}"), space.function_file("outils", id));
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, empty).unwrap();
            let made = every(&reference);
            assert_eq!(made["status"], "active", "{made}");
            assert!(made["hint"].as_str().is_some_and(|hint| hint.contains(&reference) && hint.contains("aucun code")), "{made}");
            std::fs::write(&file, full).unwrap();
            assert!(every(&reference)["hint"].is_null(), "{reference}");
        }

        // Le carnet : gardé dans les deux cas, dit quand il est vide, même complété par un autre commentaire.
        let keep = |args: Value| crate::agent_roster::notebook_write(&state, "fil-vide", &args).unwrap();
        for append in [false, true] {
            let kept = keep(json!({ "path": "scripts/mails.ts", "text": "// Relève les mails de Paul.", "append": append }));
            assert!(kept["saved"] == true && kept["hint"].as_str().unwrap().contains("--path scripts/mails.ts --text -"), "{kept}");
        }
        let made = every("scripts/mails.ts");
        assert!(made["status"] == "active" && made["hint"].as_str().unwrap().contains("scripts/mails.ts"), "{made}");
        let full = keep(json!({ "path": "scripts/mails.ts", "text": "return 1;", "append": true }));
        assert!(full["saved"] == true && full["hint"].is_null(), "{full}");
        assert!(every("scripts/mails.ts")["hint"].is_null());
        // Une note peut commencer par « // » ou « # » : ce n’est pas un script.
        assert!(keep(json!({ "path": "suivi.md", "text": "# Suivi" }))["hint"].is_null());
    }

    #[cfg(unix)]
    pub(super) async fn serve(state: &Arc<AppState>) -> u16 {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let _ = state.server.set(crate::state::ServerInfo { port });
        let router = routes().merge(crate::script_sdk::routes()).with_state(state.clone());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        port
    }

    pub(super) async fn call(state: &Arc<AppState>, command: &str, args: Value) -> AppResult<Value> {
        handle(state, command, &args).await.unwrap()
    }

    pub(super) fn journal(state: &AppState, space: &Space) -> Vec<Value> {
        let db = state.app_db.lock().unwrap();
        crate::app_db::read_journal(&db, &space_key(space), Some("automation"), 100).unwrap()
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_webhook_runs_once_created_active_and_proven() {
        let dir = tempfile::tempdir().unwrap();
        let (state, space) = setup(dir.path());
        let port = serve(&state).await;
        let http = reqwest::Client::new();

        // L’agent la crée : active tout de suite (2026-12-22, aucune validation).
        let created = agent_save(
            &state,
            &json!({ "name": "Paiement reçu", "function": "outils/echo", "input": { "source": "banque" }, "instance": "pro", "trigger": { "kind": "webhook" } }),
        )
        .unwrap();
        assert_eq!(created["status"], "active");
        let id = created["id"].as_str().unwrap().to_string();
        assert_eq!(id, "paiement-recu");
        let url = format!("http://127.0.0.1:{port}/automations/{id}");
        let secret = call(&state, "automations.secret", json!({ "id": id })).await.unwrap()["secret"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(secret.len(), 64);
        // Le secret n’est jamais rendu à l’agent ni écrit dans l’espace.
        assert!(!agent_list(&state).unwrap().to_string().contains(&secret));
        let listed = call(&state, "automations.list", Value::Null).await.unwrap();
        assert_eq!(listed["automations"][0]["status"], "active");
        assert_eq!(listed["automations"][0]["url"], json!(url));
        assert_eq!(listed["functions"].as_array().unwrap().len(), 3);

        // Elle tourne, avec son entrée, son compte et le corps reçu dans `event`.
        assert_eq!(http.post(&url).body("{}").send().await.unwrap().status(), 401, "sans preuve");
        assert_eq!(http.post(&url).header("X-Alfred-Secret", "faux").send().await.unwrap().status(), 401);
        let response = http
            .post(format!("{url}?secret={secret}&ref=42"))
            .header("Content-Type", "application/json")
            .body(r#"{"montant":12}"#)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let output: Value = response.json().await.unwrap();
        assert_eq!(output["recu"]["source"], "banque");
        assert_eq!(output["recu"]["instance"], "pro");
        assert_eq!(output["recu"]["event"]["body"], json!({ "montant": 12 }));
        assert_eq!(output["recu"]["event"]["query"], json!({ "ref": "42" }));
        assert!(!output.to_string().contains(&secret), "le secret ne passe jamais à la fonction");

        // L’agent la modifie : elle reste active, avec sa nouvelle entrée.
        let changed = agent_save(&state, &json!({ "id": id, "input": { "source": "autre" } })).unwrap();
        assert_eq!(changed["status"], "active");
        let response = http.post(&url).header("X-Alfred-Secret", &secret).send().await.unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(response.json::<Value>().await.unwrap()["recu"]["source"], "autre");
        let same = agent_save(&state, &json!({ "id": id, "name": "Autre nom" })).unwrap();
        assert_eq!(same["status"], "unchanged");

        // En pause : refusée, et une modification de l’agent l’y laisse ; régénérer le secret invalide l’ancien.
        call(&state, "automations.setEnabled", json!({ "id": id, "enabled": false })).await.unwrap();
        assert_eq!(agent_save(&state, &json!({ "id": id, "input": { "source": "pause" } })).unwrap()["status"], "paused");
        assert_eq!(http.post(&url).header("X-Alfred-Secret", &secret).send().await.unwrap().status(), 403);
        call(&state, "automations.setEnabled", json!({ "id": id, "enabled": true })).await.unwrap();
        let rotated = call(&state, "automations.rotate", json!({ "id": id })).await.unwrap()["secret"].clone();
        assert_eq!(http.post(&url).header("X-Alfred-Secret", &secret).send().await.unwrap().status(), 401);
        let response = http.get(&url).header("Authorization", format!("Bearer {}", rotated.as_str().unwrap())).send().await.unwrap();
        assert_eq!(response.status(), 200);

        // Journal : réussites et refus, jamais le secret.
        let entries = journal(&state, &space);
        assert!(entries.iter().any(|entry| entry["status"] == "ok" && entry["summary"] == "appel HTTP → outils/echo — Aucun agent lancé."));
        assert!(entries.iter().any(|entry| entry["summary"].as_str().unwrap().contains("refusé : elle est en pause")));
        assert!(entries.iter().any(|entry| entry["summary"].as_str().unwrap().contains("refusé : preuve du secret")));
        assert!(!serde_json::to_string(&entries).unwrap().contains(&secret));

        // Une automatisation d’un autre déclencheur ne répond pas par HTTP.
        call(&state, "automations.save", json!({ "name": "Rapport", "function": "outils/echo", "trigger": { "kind": "script" } })).await.unwrap();
        assert_eq!(http.post(format!("http://127.0.0.1:{port}/automations/rapport")).send().await.unwrap().status(), 404);

        // Supprimée : 404. L’agent supprime aussi celle de l’utilisateur (AP-101) ; le Journal garde ce qu’elle faisait.
        agent_remove(&state, &json!({ "id": "rapport" })).unwrap();
        let entries = crate::app_db::read_journal(&state.app_db.lock().unwrap(), &space_key(&space), None, 100).unwrap();
        let removed = entries.into_iter().find(|entry| entry["subject"] == "automation:rapport").unwrap();
        assert_eq!(removed["detail"]["before"]["trigger"]["kind"], "script", "{removed}");
        agent_remove(&state, &json!({ "id": id })).unwrap();
        assert_eq!(http.post(&url).send().await.unwrap().status(), 404);
    }

    /// AP-143 : le retour d’une automatisation porte son nom comme sujet ; un autre travail n’en invente pas.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_return_is_about_its_automation() {
        let dir = tempfile::tempdir().unwrap();
        let (state, _space) = setup(dir.path());
        call(&state, "automations.save", json!({ "name": "Relevé des mails", "function": "outils/echo", "trigger": { "kind": "script" } })).await.unwrap();
        assert_eq!(crate::pill::tell::subject_of(&state, "releve-des-mails").as_deref(), Some("Relevé des mails"));
        assert_eq!(crate::pill::tell::subject_of(&state, "auto-inconnu"), None);
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn the_planning_runs_each_planned_minute_once() {
        let dir = tempfile::tempdir().unwrap();
        let (state, space) = setup(dir.path());
        let created = call(
            &state,
            "automations.save",
            json!({ "name": "Relevé", "function": "outils/echo", "input": { "n": 1 }, "trigger": { "kind": "cron", "cron": "*/5 * * * *" } }),
        )
        .await
        .unwrap();
        let id = created["id"].as_str().unwrap().to_string();
        // Une seconde, en pause : ne part pas.
        call(&state, "automations.save", json!({ "name": "Pause", "function": "outils/echo", "enabled": false, "trigger": { "kind": "cron", "cron": "* * * * *" } })).await.unwrap();

        assert!(tick(&state, at("2026-11-25 10:01")).is_empty(), "minute non prévue");
        assert_eq!(tick(&state, at("2026-11-25 10:05")), vec![id.clone()]);
        assert!(tick(&state, at("2026-11-25 10:05")).is_empty(), "même minute : une seule fois");
        for _ in 0..50 {
            if journal(&state, &space).iter().any(|entry| entry["status"] == "ok") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let entries = journal(&state, &space);
        let entry = entries.iter().find(|entry| entry["subject"] == json!(id)).expect("passage au journal");
        assert_eq!(entry["status"], "ok");
        assert_eq!(entry["summary"], "planning → outils/echo — Aucun agent lancé.");
        assert_eq!(entry["detail"]["output"]["recu"]["n"], 1);
        let listed = call(&state, "automations.list", Value::Null).await.unwrap();
        let item = &listed["automations"].as_array().unwrap().iter().find(|item| item["id"] == json!(id)).unwrap().clone();
        assert_eq!(item["lastStatus"], "ok");
        assert_eq!(item["lastTrigger"], "planning");
        assert!(item["nextRunAt"].is_string());

        // L’agent change le planning : il vaut tout de suite.
        agent_save(&state, &json!({ "id": id, "trigger": { "kind": "cron", "cron": "* * * * *" } })).unwrap();
        assert_eq!(tick(&state, at("2026-11-25 10:06")), vec![id.clone()]);

        // Planning invalide refusé à l’enregistrement.
        let refused = call(&state, "automations.save", json!({ "name": "X", "function": "outils/echo", "trigger": { "kind": "cron", "cron": "99 * * * *" } })).await;
        assert!(refused.unwrap_err().message.contains("Planning invalide"));
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_script_triggers_an_automation_through_the_sdk() {
        let dir = tempfile::tempdir().unwrap();
        let (state, space) = setup(dir.path());
        let _port = serve(&state).await;
        // Une fonction bash du module déclenche l’automatisation par le pont du SDK.
        let mut manifest = space.module("outils").unwrap();
        manifest.functions.push(FunctionDecl { id: "declencheur".into(), runtime: Runtime::Bash, ..Default::default() });
        space.write_module(&manifest).unwrap();
        std::fs::write(
            space.module_dir("outils").join("functions/declencheur.sh"),
            "cat >/dev/null\ncurl -s -X POST \"$ALFRED_SDK_URL/automations.trigger\" -H \"Authorization: Bearer $ALFRED_SDK_TOKEN\" -H 'Content-Type: application/json' -d '{\"id\":\"rapport\",\"event\":{\"fichier\":\"a.csv\"}}'\n",
        )
        .unwrap();
        call(&state, "automations.save", json!({ "name": "Rapport", "function": "outils/echo", "trigger": { "kind": "script" } })).await.unwrap();
        let output = crate::functions::call(&state, "outils/declencheur", json!({}), "test").await.unwrap();
        assert_eq!(output["ok"]["recu"]["event"]["from"], "outils/declencheur", "{output}");
        assert_eq!(output["ok"]["recu"]["event"]["data"], json!({ "fichier": "a.csv" }));

        // Échec de la fonction : noté au Journal avec son message, et dans l’état.
        call(&state, "automations.save", json!({ "id": "rapport", "function": "outils/boum" })).await.unwrap();
        let failed = crate::functions::call(&state, "outils/declencheur", json!({}), "test").await.unwrap();
        assert!(failed["error"]["message"].as_str().unwrap().contains("panne du service"), "{failed}");
        let listed = call(&state, "automations.list", Value::Null).await.unwrap();
        assert_eq!(listed["automations"][0]["lastStatus"], "error");

        // Exécution manuelle d’une automatisation en pause : permise, c’est le geste de l’utilisateur.
        call(&state, "automations.save", json!({ "id": "rapport", "function": "outils/echo", "enabled": false })).await.unwrap();
        let manual = call(&state, "automations.runNow", json!({ "id": "rapport" })).await.unwrap();
        assert_eq!(manual["ok"], true);
        // Le planning, lui, n’accepte pas la clé réservée.
        let refused = call(&state, "automations.save", json!({ "id": "rapport", "input": { "event": 1 } })).await;
        assert!(refused.is_err());
        // Deux passages à la fois : refusé.
        call(&state, "automations.save", json!({ "name": "Long", "function": "outils/lent", "trigger": { "kind": "script" } })).await.unwrap();
        let first = tokio::spawn({
            let state = state.clone();
            async move { call(&state, "automations.runNow", json!({ "id": "long" })).await }
        });
        tokio::time::sleep(Duration::from_millis(300)).await;
        let second = call(&state, "automations.runNow", json!({ "id": "long" })).await.unwrap();
        assert_eq!(second["ok"], false);
        assert!(second["error"].as_str().unwrap().contains("pas fini"));
        assert_eq!(first.await.unwrap().unwrap()["ok"], true);
    }

    /// AP-66 : « Arrêter » coupe un passage sans agent, qui finit arrêté et non en échec ; un second passage peut partir.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_running_passage_can_be_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let (state, space) = setup(dir.path());
        call(&state, "automations.save", json!({ "name": "Arret", "function": "outils/lent", "trigger": { "kind": "script" } })).await.unwrap();
        assert_eq!(call(&state, "automations.stop", json!({ "id": "arret" })).await.unwrap()["stopped"], false, "rien ne tourne");
        let running = tokio::spawn({
            let state = state.clone();
            async move { call(&state, "automations.runNow", json!({ "id": "arret" })).await }
        });
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(call(&state, "automations.stop", json!({ "id": "arret", "conversation": "auto-autre" })).await.unwrap()["stopped"], false);
        assert_eq!(call(&state, "automations.stop", json!({ "id": "arret" })).await.unwrap()["stopped"], true);
        running.await.unwrap().unwrap();
        let listed = call(&state, "automations.list", json!({})).await.unwrap();
        let line = listed["automations"].as_array().unwrap().iter().find(|line| line["id"] == "arret").unwrap().clone();
        assert_eq!((line["running"].as_bool(), line["lastStatus"].as_str()), (Some(false), Some("stopped")), "{line}");
        let entry = &journal(&state, &space)[0];
        assert_eq!((entry["status"].as_str(), entry["detail"]["stopped"].as_bool()), (Some("ok"), Some(true)), "{entry}");
        assert!(entry["summary"].as_str().unwrap().contains("arrêté par l’utilisateur"), "{entry}");
        // Un « en cours » resté dans la base après une fermeture d’Alfred ne se montre pas comme un travail.
        record_run(&state, &space_key(&space), "arret", "running", None, None);
        let listed = call(&state, "automations.list", json!({})).await.unwrap();
        assert!(listed["automations"].as_array().unwrap().iter().any(|line| line["id"] == "arret" && line["lastStatus"] == "stopped"));
    }

    /// AP-81 : l’agent d’une étape est arrêté dans la page ou la pastille. Le passage finit arrêté,
    /// sans alerte.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_stopped_agent_step_is_a_stopped_run() {
        let dir = tempfile::tempdir().unwrap();
        let (state, space) = setup(dir.path());
        gives(&space, "cas", &launching(json!({ "instruction": "Trie." })));
        let mut events = state.events.subscribe();
        let alerts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        tokio::spawn({
            let (state, alerts) = (state.clone(), alerts.clone());
            async move {
                while let Ok(event) = events.recv().await {
                    match event.name.as_str() {
                        "automation:agent" => {
                            let id = event.payload["requestId"].as_str().unwrap().to_string();
                            let _ = state.resolve_ui(&id, Ok(json!({ "status": "cancelled", "text": "" })));
                        }
                        "automation:alert" => {
                            alerts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        }
                        _ => {}
                    }
                }
            }
        });
        call(&state, "automations.save", json!({ "name": "Suite", "trigger": { "kind": "script" }, "action": { "kind": "steps", "steps": [
            { "function": "outils/echo" },
            { "function": "outils/cas" }
        ] } })).await.unwrap();
        let ran = call(&state, "automations.runNow", json!({ "id": "suite" })).await.unwrap();
        assert_eq!((&ran["ok"], &ran["stopped"], &ran["output"]), (&json!(true), &json!(true), &Value::Null), "{ran}");
        let listed = call(&state, "automations.list", json!({})).await.unwrap();
        assert_eq!(listed["automations"][0]["lastStatus"], "stopped", "{listed}");
        assert_eq!(alerts.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    /// AP-66 : l’agent d’un passage s’arrête par la coquille ; la conversation arrêtée par l’utilisateur n’est pas un échec.
    #[test]
    fn a_stopped_conversation_is_not_a_failure() {
        let answer = agent_outcome(Ok(json!({ "status": "cancelled", "text": "" })), "auto-arretee", 5);
        assert!(answer.is_err());
        assert!(halted().lock().unwrap().remove("auto-arretee"));
    }

    #[test]
    fn conditions_compare_one_reference_with_one_value() {
        let context = Context {
            event: json!({ "body": { "type": "paiement", "montant": "12" } }),
            steps: vec![json!({ "items": [1, 2], "total": 3 })],
            prev: json!({ "total": 3, "nom": "acme", "vide": [] }),
        };
        let yes = |text: &str| holds(&parse_condition(text, 1).unwrap(), &context);
        assert_eq!(mixed_text(&json!({ "title": "Notes", "description": "Il y a $prev.total notes" })), Some("Il y a $prev.total notes"));
        assert_eq!(mixed_text(&json!({ "description": "$prev.message" })), None);
        assert!(yes("$prev.total > 2"));
        assert!(yes("$prev.total >= 3"));
        assert!(!yes("$prev.total < 3"));
        assert!(yes("$prev.total == 3"));
        assert!(yes("$prev.total = \"3\""), "nombre et texte numérique");
        assert!(yes("$event.body.type == \"paiement\""));
        assert!(yes("$event.body.type == paiement"), "mot nu : un texte");
        assert!(yes("$event.body.montant > 10"), "texte numérique comparé en nombre");
        assert!(yes("$steps.1.items contient 2"));
        assert!(yes("$prev.nom contient cm"));
        assert!(yes("$prev contient nom"), "clé d’un objet");
        assert!(yes("$prev.vide vide"));
        assert!(yes("$steps.1.items non-vide"));
        assert!(yes("$prev.total existe"));
        assert!(!yes("$prev.absent existe"));
        assert!(yes("$prev.absent vide"));
        assert!(yes("$prev.nom != autre"));
        for bad in ["prev.total > 1", "$prev.total", "$prev.total ~ 1", "$steps.2.x existe", "$steps.0 existe", "$autre existe", "$prev..x existe"] {
            assert!(parse_condition(bad, 1).is_err(), "{bad}");
        }
        // Références dans une entrée : valeur entière remplacée, `$$` échappe.
        let input = json!({ "total": "$prev.total", "items": ["$steps.1.items", "$$prev"], "type": "$event.body.type", "fixe": 2 });
        assert_eq!(
            substitute(&context, &input),
            json!({ "total": 3, "items": [[1, 2], "$prev"], "type": "paiement", "fixe": 2 })
        );
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn steps_chain_outputs_and_follow_their_conditions() {
        let dir = tempfile::tempdir().unwrap();
        let (state, space) = setup(dir.path());
        let _port = serve(&state).await;
        let steps = json!({ "kind": "steps", "steps": [
            { "function": "outils/echo", "input": { "n": 5 } },
            { "function": "outils/echo", "input": { "double": "$prev.recu.n", "premier": "$steps.1.recu" }, "when": "$prev.recu.n > 3" },
            { "function": "outils/echo", "input": {}, "when": "$prev.recu.n > 100" },
            { "function": "outils/boum", "onError": "continue" },
            { "function": "outils/echo", "input": { "erreur": "$prev.error" }, "stopIf": "$prev.recu.erreur contient panne" },
            { "function": "outils/echo", "input": { "jamais": true } }
        ] });
        let created = call(&state, "automations.save", json!({ "name": "Chaîne", "action": steps, "trigger": { "kind": "script" } })).await.unwrap();
        let id = created["id"].as_str().unwrap().to_string();
        let run = call(&state, "automations.runNow", json!({ "id": id })).await.unwrap();
        assert_eq!(run["ok"], true, "{run}");
        assert!(run["output"]["recu"]["erreur"].as_str().unwrap().contains("panne du service"), "{run}");

        let entries: Vec<String> = journal(&state, &space).iter().rev().map(|e| e["summary"].as_str().unwrap().to_string()).collect();
        assert_eq!(
            entries,
            vec![
                "étape 1/6 outils/echo : réussie",
                "étape 2/6 outils/echo : réussie",
                "étape 3/6 outils/echo : passée (« $prev.recu.n > 100 » est faux)",
                "étape 4/6 outils/boum : échec",
                "étape 5/6 outils/echo : réussie",
                "arrêt après l’étape 5 (« $prev.recu.erreur contient panne » est vrai)",
                "exécution manuelle → 6 étapes : outils/echo → outils/echo → outils/echo → outils/boum → outils/echo → outils/echo — Aucun agent lancé.",
            ]
        );
        let second = journal(&state, &space).into_iter().find(|e| e["summary"] == "étape 2/6 outils/echo : réussie").unwrap();
        assert_eq!(second["detail"]["output"]["recu"], json!({ "double": 5, "premier": { "n": 5 } }));

        // Une étape qui échoue sans « continuer » arrête le passage en échec.
        call(&state, "automations.save", json!({ "id": id, "action": { "kind": "steps", "steps": [
            { "function": "outils/boum" }, { "function": "outils/echo" }
        ] } })).await.unwrap();
        let failed = call(&state, "automations.runNow", json!({ "id": id })).await.unwrap();
        assert_eq!(failed["ok"], false);
        assert!(failed["error"].as_str().unwrap().starts_with("Étape 1 (outils/boum)"), "{failed}");

        // Vérifications à l’enregistrement : référence vers une étape à venir, condition illisible, aucune étape.
        for (action, expected) in [
            (json!({ "kind": "steps", "steps": [{ "function": "outils/echo", "input": { "x": "$steps.1.y" } }] }), "étapes 1 à 0"),
            (json!({ "kind": "steps", "steps": [{ "function": "outils/echo", "when": "$prev.x environ 3" }] }), "Condition invalide"),
            (json!({ "kind": "steps", "steps": [] }), "au moins une étape"),
            (json!({ "kind": "steps", "steps": [{ "function": "outils/absente" }] }), "n’est pas déclarée"),
        ] {
            let error = call(&state, "automations.save", json!({ "id": id, "action": action })).await.unwrap_err().message;
            assert!(error.contains(expected), "{error}");
        }
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_script_action_stays_active_when_its_code_changes() {
        let dir = tempfile::tempdir().unwrap();
        let (state, space) = setup(dir.path());
        let _port = serve(&state).await;
        // Le script appelle deux fonctions de l’espace par le pont et décide entre elles.
        let mut manifest = space.module("outils").unwrap();
        manifest.functions.push(FunctionDecl { id: "chef".into(), runtime: Runtime::Bash, ..Default::default() });
        space.write_module(&manifest).unwrap();
        let script = space.module_dir("outils").join("functions/chef.sh");
        std::fs::write(
            &script,
            "cat >/dev/null\nr=$(curl -s -X POST \"$ALFRED_SDK_URL/functions.call\" -H \"Authorization: Bearer $ALFRED_SDK_TOKEN\" -H 'Content-Type: application/json' -d '{\"function\":\"echo\",\"input\":{\"a\":1}}')\nprintf '{\"premier\":%s}' \"$r\"\n",
        )
        .unwrap();
        let created = call(&state, "automations.save", json!({
            "name": "Chef", "action": { "kind": "script", "function": "outils/chef" }, "trigger": { "kind": "script" }
        })).await.unwrap();
        let id = created["id"].as_str().unwrap().to_string();
        let run = call(&state, "automations.runNow", json!({ "id": id })).await.unwrap();
        assert_eq!(run["output"]["premier"]["ok"]["recu"]["a"], 1, "{run}");
        let listed = call(&state, "automations.list", Value::Null).await.unwrap();
        assert!(listed["automations"][0]["scriptFile"].as_str().unwrap().ends_with("functions/chef.sh"));

        // Le code change : elle reste active et tourne avec le nouveau code (revalidation retirée le 2026-12-22).
        std::fs::write(&script, "cat >/dev/null\necho '{\"autre\":true}'\n").unwrap();
        let listed = call(&state, "automations.list", Value::Null).await.unwrap();
        assert_eq!(listed["automations"][0]["status"], "active");
        let run = call(&state, "automations.runNow", json!({ "id": id })).await.unwrap();
        assert_eq!(run["output"], json!({ "autre": true }));

        // Un script vide se crée dans le module « automatisations », sans écraser un fichier.
        let made = call(&state, "automations.newScript", json!({ "name": "Rapport du soir", "runtime": "python" })).await.unwrap();
        assert_eq!(made["reference"], "automatisations/rapport-du-soir");
        let text = std::fs::read_to_string(made["file"].as_str().unwrap()).unwrap();
        assert!(text.contains("import alfred"));
        let again = call(&state, "automations.newScript", json!({ "name": "Rapport du soir", "runtime": "ts" })).await.unwrap();
        assert_eq!(again["reference"], "automatisations/rapport-du-soir-2");
        assert!(std::fs::read_to_string(again["file"].as_str().unwrap()).unwrap().contains("@alfred/sdk"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_agent_action_opens_a_new_scoped_conversation_and_reports_it() {
        let dir = tempfile::tempdir().unwrap();
        let (state, space) = setup(dir.path());
        // L’interface simulée : elle répond à chaque demande de passage agentique.
        let asked = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
        let mut events = state.events.subscribe();
        tokio::spawn({
            let (state, asked) = (state.clone(), asked.clone());
            async move {
                while let Ok(event) = events.recv().await {
                    if event.name != "automation:agent" {
                        continue;
                    }
                    asked.lock().unwrap().push(event.payload.clone());
                    let id = event.payload["requestId"].as_str().unwrap().to_string();
                    let lent = event.payload["context"] == json!("lent");
                    let answer = if lent {
                        json!({ "status": "timeout", "text": "" })
                    } else {
                        json!({ "status": "done", "text": "Trois relances envoyées." })
                    };
                    let _ = state.resolve_ui(&id, Ok(answer));
                }
            }
        });
        gives(&space, "cas", &launching(json!({ "instruction": "Relance les impayés.", "maxMinutes": 5, "context": "acme" })));
        let created = agent_save(&state, &json!({
            "name": "Relances", "action": { "kind": "script", "function": "outils/cas" },
            "trigger": { "kind": "script" }
        })).unwrap();
        let id = created["id"].as_str().unwrap().to_string();
        assert_eq!(created["status"], "active");

        let subject = json!({ "kind": "function", "module": "outils", "reference": "outils/echo" });
        let output = call(&state, "frame.automations.trigger", json!({ "id": id, "event": { "client": "acme" }, "subject": subject })).await.unwrap();
        assert_eq!(output["message"], "Trois relances envoyées.");
        let conversation = output["conversation"].as_str().unwrap().to_string();
        assert!(conversation.starts_with("auto-"));
        let request = asked.lock().unwrap()[0].clone();
        assert_eq!(request["conversation"], json!(conversation));
        assert_eq!(request["maxMinutes"], 5);
        assert_eq!(request["context"], json!("acme"));
        let text = request["text"].as_str().unwrap();
        assert!(text.starts_with("Relance les impayés."));
        assert!(text.contains("Personne ne regarde"));
        let cwd = std::path::PathBuf::from(request["cwd"].as_str().unwrap());
        assert!(cwd.ends_with(".alfred/automations/relances") && cwd.is_dir(), "{cwd:?}");

        // Périmètre : toutes les fonctions de l’espace, aucun module à modifier.
        let scope = crate::app_db::agent_scope(&state.app_db.lock().unwrap(), &conversation).unwrap().unwrap();
        assert_eq!(scope.module, "automatisation:relances");
        assert_eq!(scope.functions, vec!["outils/echo", "outils/lent", "outils/boum", "outils/cas"]);

        // Journal : le passage et le lien vers sa conversation ; la ligne de la page le garde aussi.
        let entry = journal(&state, &space).into_iter().find(|e| e["subject"] == json!(id)).unwrap();
        assert_eq!(entry["summary"], "script outils/echo → script outils/cas — Agent lancé (Alfred) : Un.");
        assert_eq!(entry["detail"]["conversation"], json!(conversation));
        let listed = call(&state, "automations.list", Value::Null).await.unwrap();
        assert_eq!(listed["automations"][0]["lastConversation"], json!(conversation));

        // Durée dépassée : échec, conversation nommée quand même ; chaque passage a sa conversation.
        gives(&space, "cas", &launching(json!({ "instruction": "Relance les impayés.", "maxMinutes": 5, "context": "lent" })));
        let late = call(&state, "frame.automations.trigger", json!({ "id": id, "event": "lent", "subject": subject })).await;
        assert!(late.unwrap_err().message.contains("dépassé 5 minutes"));
        let entry = journal(&state, &space).into_iter().find(|e| e["status"] == "error").unwrap();
        assert_ne!(entry["detail"]["conversation"], json!(conversation));
    }

    /// L’agent d’une page : la page déclarée dans `module.json`, ou celle qui place ses conversations (son agent est
    /// celui de sa dernière conversation, figé pour la conversation du passage). Une conversation existante doit être
    /// de cette page, et garde son périmètre.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_agent_action_can_use_the_agent_of_a_page() {
        use crate::agent_pages::AgentPageDecl;
        use crate::space::{PageDecl, Placement};
        let dir = tempfile::tempdir().unwrap();
        let (state, space) = setup(dir.path());
        let page = |id: &str, title: &str, agent: Option<AgentPageDecl>| PageDecl {
            id: id.into(),
            title: title.into(),
            icon: None,
            description: String::new(),
            placement: Placement::Tab { section: String::new() },
            uses: Default::default(),
            per_instance: None,
            agent,
        };
        let declared = AgentPageDecl {
            instruction: "Réponds sur la météo.".into(),
            provider: Some("claude".into()),
            model: Some("sonnet".into()),
            ..Default::default()
        };
        let mut manifest = ModuleManifest { id: "meteo".into(), name: "Météo".into(), ..Default::default() };
        manifest.pages = vec![page("accueil", "Météo", Some(declared)), page("carte", "Carte", None), page("vide", "Vide", None)];
        space.write_module(&manifest).unwrap();
        let spec = json!({ "instruction": "Commente la carte.", "provider": "codex" }).to_string();
        state.app_db.lock().unwrap().execute(
            "INSERT INTO agent_page_specs (conversation, space, module, page, spec) VALUES ('c-1', ?1, 'meteo', 'meteo/carte', ?2)",
            params![space_key(&space), spec],
        ).unwrap();
        let asked = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
        let mut events = state.events.subscribe();
        tokio::spawn({
            let (state, asked) = (state.clone(), asked.clone());
            async move {
                while let Ok(event) = events.recv().await {
                    if event.name == "automation:agent" {
                        asked.lock().unwrap().push(event.payload.clone());
                        let id = event.payload["requestId"].as_str().unwrap().to_string();
                        let _ = state.resolve_ui(&id, Ok(json!({ "status": "done", "text": "Fait." })));
                    }
                }
            }
        });
        // Chaque automatisation a sa fonction, qui rend son `launch`.
        let launches = |name: &str, extra: Value| {
            let mut launch = json!({ "instruction": "Fais le point." });
            for (key, value) in extra.as_object().unwrap() {
                launch[key] = value.clone();
            }
            gives(&space, name, &launching(launch));
            json!({ "kind": "script", "function": format!("outils/{name}") })
        };
        let save = |name: &str, extra: Value| {
            let action = launches(&name.to_lowercase(), extra);
            call(&state, "automations.save", json!({ "name": name, "trigger": { "kind": "script" }, "action": action }))
        };

        // Sans agent, absente, ou document sur une conversation existante : le passage échoue, avec la raison.
        for (name, extra, expected) in [
            ("Vide", json!({ "page": { "reference": "meteo/vide" } }), "n’a pas d’agent"),
            ("Absente", json!({ "page": { "reference": "meteo/absente" } }), "n’est pas dans l’espace"),
            ("Double", json!({ "conversation": "conv-1", "page": { "reference": "meteo/accueil", "document": { "id": "a.md" } } }),
             "Un document se choisit pour une conversation neuve"),
        ] {
            let id = save(name, extra).await.unwrap()["id"].clone();
            let run = call(&state, "automations.runNow", json!({ "id": id })).await.unwrap();
            assert!(run["error"].as_str().unwrap().contains(expected), "{run}");
        }
        assert!(asked.lock().unwrap().is_empty());

        // Page déclarée, sur un document : une conversation neuve de la page, avec son modèle prévu et le document.
        let created = save("Point", json!({ "page": { "reference": "meteo/accueil", "document": { "id": "2026/rapport.md", "title": "Rapport" } } })).await.unwrap();
        let id = created["id"].as_str().unwrap().to_string();
        let run = call(&state, "automations.runNow", json!({ "id": id })).await.unwrap();
        assert_eq!(run["ok"], true, "{run}");
        let conversation = run["output"]["conversation"].as_str().unwrap().to_string();
        assert!(conversation.starts_with("auto-"));
        let request = asked.lock().unwrap()[0].clone();
        assert_eq!(request["conversation"], json!(conversation));
        assert_eq!(request["page"]["reference"], "meteo/accueil");
        assert_eq!(request["page"]["title"], "Météo");
        assert_eq!(request["page"]["declared"], json!({ "provider": "claude", "model": "sonnet", "effort": null }));
        assert_eq!(request["page"]["document"], json!({ "id": "2026/rapport.md", "title": "Rapport" }));
        let text = request["text"].as_str().unwrap();
        assert!(text.starts_with("Fais le point."));
        assert!(text.contains("avec ce que la page t’offre"), "{text}");
        assert!(!text.contains("alfred run"), "pas les fonctions de tout l’espace : {text}");
        assert!(request.get("cwd").is_none(), "le dossier est celui de la page, donné à la session");
        // Ni périmètre de l’automatisation, ni agent figé : la déclaration est relue à chaque session.
        {
            let db = state.app_db.lock().unwrap();
            assert!(crate::app_db::agent_scope(&db, &conversation).unwrap().is_none());
            let frozen: Option<String> = db.query_row("SELECT spec FROM agent_page_specs WHERE conversation = ?1", [&conversation], |row| row.get(0)).optional().unwrap();
            assert!(frozen.is_none());
        }
        let listed = call(&state, "automations.list", json!({})).await.unwrap();
        let item = listed["automations"].as_array().unwrap().iter().find(|item| item["id"] == json!(id)).unwrap().clone();
        assert_eq!(item["status"], "active");
        assert_eq!(item["summary"], "script outils/point");

        // Page qui place ses conversations : son agent (celui de sa dernière conversation) est figé pour le passage.
        let created = save("Carte", json!({ "page": { "reference": "meteo/carte" } })).await.unwrap();
        let run = call(&state, "automations.runNow", json!({ "id": created["id"] })).await.unwrap();
        let conversation = run["output"]["conversation"].as_str().unwrap().to_string();
        let request = asked.lock().unwrap()[1].clone();
        assert_eq!(request["page"]["declared"]["provider"], "codex");
        assert_eq!(request["page"]["document"], Value::Null);
        let (page, frozen): (String, String) = state.app_db.lock().unwrap().query_row(
            "SELECT page, spec FROM agent_page_specs WHERE conversation = ?1", [&conversation], |row| Ok((row.get(0)?, row.get(1)?)),
        ).unwrap();
        assert_eq!((page.as_str(), frozen.as_str()), ("meteo/carte", spec.as_str()));

        // Conversation existante : elle doit être de cette page ; elle garde l’agent et le périmètre de sa page.
        let keep = |id: &str, reference: &str| {
            let data = json!({ "id": id, "title": "Suivi météo", "archived": false, "autonomy": "workspace",
                               "origin": { "reference": reference, "title": "Météo", "agent": true } });
            state.app_db.lock().unwrap().execute(
                "INSERT INTO conversations (id, space, updated_at, data) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (id) DO UPDATE SET data = excluded.data",
                params![id, space_key(&space), crate::app_db::now(), data.to_string()],
            ).unwrap();
        };
        keep("conv-p", "meteo/carte");
        let created = save("Suivi", json!({ "conversation": "conv-p", "page": { "reference": "meteo/accueil" } })).await.unwrap();
        let id = created["id"].as_str().unwrap().to_string();
        let run = call(&state, "automations.runNow", json!({ "id": id })).await.unwrap();
        assert_eq!(run["ok"], false);
        assert!(run["error"].as_str().unwrap().contains("n’est pas une conversation de la page meteo/accueil"), "{run}");
        keep("conv-p", "meteo/accueil");
        let run = call(&state, "automations.runNow", json!({ "id": id })).await.unwrap();
        assert_eq!(run["output"], json!({ "conversation": "conv-p", "message": "Fait." }));
        let request = asked.lock().unwrap().last().cloned().unwrap();
        assert_eq!(request["existing"], true);
        assert_eq!(request["pageAgent"], true);
        assert!(request["text"].as_str().unwrap().contains("avec ce que la page t’offre"));
        let refused = call(&state, "automations.agentScope", json!({ "conversation": "conv-p", "automation": id, "on": true })).await;
        assert!(refused.is_err(), "le périmètre de l’automatisation ne remplace pas celui de la page");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_agent_action_can_post_to_an_existing_conversation() {
        let dir = tempfile::tempdir().unwrap();
        let (state, space) = setup(dir.path());
        let asked = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
        let hold = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut events = state.events.subscribe();
        tokio::spawn({
            let (state, asked, hold) = (state.clone(), asked.clone(), hold.clone());
            async move {
                while let Ok(event) = events.recv().await {
                    if event.name == "automation:agent" {
                        asked.lock().unwrap().push(event.payload.clone());
                        let id = event.payload["requestId"].as_str().unwrap().to_string();
                        if !hold.load(std::sync::atomic::Ordering::SeqCst) {
                            let _ = state.resolve_ui(&id, Ok(json!({ "status": "done", "text": "Noté." })));
                        }
                    }
                }
            }
        });
        let save = |id: &str, archived: bool, autonomy: &str| {
            let data = json!({ "id": id, "title": "Suivi des ventes", "archived": archived, "autonomy": autonomy });
            state.app_db.lock().unwrap().execute(
                "INSERT INTO conversations (id, space, updated_at, data) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (id) DO UPDATE SET data = excluded.data",
                params![id, space_key(&space), crate::app_db::now(), data.to_string()],
            ).unwrap();
        };
        gives(&space, "cas", &launching(json!({ "instruction": "Note la vente.", "conversation": "conv-1" })));
        let created = agent_save(&state, &json!({
            "name": "Suivi", "trigger": { "kind": "script" }, "action": { "kind": "script", "function": "outils/cas" }
        })).unwrap();
        let id = created["id"].as_str().unwrap().to_string();

        // Supprimée, archivée, ou dans un autre mode : le passage échoue, la raison va au Journal.
        let failure = || async {
            let run = call(&state, "automations.runNow", json!({ "id": id })).await.unwrap();
            assert_eq!(run["ok"], false);
            run["error"].as_str().unwrap().to_string()
        };
        assert!(failure().await.contains("a été supprimée"));
        save("conv-1", true, "workspace");
        assert!(failure().await.contains("« Suivi des ventes » est archivée"));
        // Le fil d’un agent se nomme par son agent, jamais par son titre (AP-121).
        state.app_db.lock().unwrap().execute(
            "UPDATE conversations SET data = json_set(data, '$.thread', json('true')) WHERE id = 'conv-1'", [],
        ).unwrap();
        assert!(failure().await.contains("« Alfred » est archivée"));
        save("conv-1", false, "strict");
        assert!(failure().await.contains("Toujours demander"));
        assert!(asked.lock().unwrap().is_empty(), "rien n’a été envoyé");
        let entry = journal(&state, &space).into_iter().next().unwrap();
        assert_eq!(entry["detail"]["conversation"], "conv-1");
        assert!(entry["detail"]["error"].as_str().unwrap().contains("Toujours demander"));

        // Prête, dans le mode d’Alfred (AP-68) : le message part dans cette conversation, marqué par l’automatisation.
        save("conv-1", false, "ask");
        let run = call(&state, "automations.runNow", json!({ "id": id })).await.unwrap();
        assert_eq!(run["output"], json!({ "conversation": "conv-1", "message": "Noté." }));
        let request = asked.lock().unwrap()[0].clone();
        assert_eq!(request["existing"], true);
        assert_eq!(request["conversation"], "conv-1");
        assert_eq!(request["title"], "Suivi des ventes");
        assert!(request["text"].as_str().unwrap().contains("vient de l’automatisation « Suivi »"));

        // Le périmètre A-15 ne vaut que pendant le tour du passage, puis celui d’avant revient.
        let scope_of = || crate::app_db::agent_scope(&state.app_db.lock().unwrap(), "conv-1").unwrap();
        let borrow = |conversation: &str, on: bool| {
            let args = json!({ "conversation": conversation, "automation": id, "on": on });
            let state = state.clone();
            async move { call(&state, "automations.agentScope", args).await }
        };
        assert!(borrow("conv-1", true).await.is_err(), "aucun passage en cours");
        let page = crate::app_db::AgentScope { module: "ventes".into(), functions: vec!["outils/echo".into()], ..Default::default() };
        for before in [Some(page), None] {
            match &before {
                Some(scope) => crate::app_db::set_agent_scope(&state.app_db.lock().unwrap(), "conv-1", scope).unwrap(),
                None => {
                    state.app_db.lock().unwrap().execute("DELETE FROM agent_scopes WHERE conversation = 'conv-1'", []).unwrap();
                }
            }
            hold.store(true, std::sync::atomic::Ordering::SeqCst);
            let sent = asked.lock().unwrap().len();
            let running = tokio::spawn({
                let (state, id) = (state.clone(), id.clone());
                async move { call(&state, "automations.runNow", json!({ "id": id })).await.unwrap() }
            });
            wait_until(|| asked.lock().unwrap().len() == sent + 1).await;
            borrow("conv-1", true).await.unwrap();
            assert_eq!(scope_of().unwrap().module, "automatisation:suivi");
            // Une autre conversation ne reçoit rien.
            assert!(borrow("conv-2", true).await.is_err());
            borrow("conv-1", false).await.unwrap();
            assert_eq!(scope_of(), before);
            let request = asked.lock().unwrap().last().cloned().unwrap();
            let _ = state.resolve_ui(request["requestId"].as_str().unwrap(), Ok(json!({ "status": "done", "text": "Noté." })));
            assert_eq!(running.await.unwrap()["ok"], true);
        }
    }

    /// AP-63 : un agent qui n’a pas pu faire son travail le déclare. Le passage échoue avec sa cause ; Alfred le montre une
    /// fois tant que la panne dure, même vue, et de nouveau après un passage réussi.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_agent_that_cannot_work_fails_its_run_and_is_shown_once() {
        let dir = tempfile::tempdir().unwrap();
        let (state, space) = setup(dir.path());
        gives(&space, "cas", &launching(json!({ "instruction": "Relève les mails.", "maxMinutes": 5 })));
        let broken = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let alerts = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
        let mut events = state.events.subscribe();
        tokio::spawn({
            let (state, broken, alerts) = (state.clone(), broken.clone(), alerts.clone());
            async move {
                while let Ok(event) = events.recv().await {
                    if event.name == "automation:alert" {
                        alerts.lock().unwrap().push(event.payload.clone());
                    }
                    if event.name != "automation:agent" {
                        continue;
                    }
                    if broken.load(std::sync::atomic::Ordering::SeqCst) {
                        let conversation = event.payload["conversation"].as_str().unwrap();
                        let answer = crate::agent_tools::run_tool(&state, conversation, "notify", &json!({ "title": "Connexion à la messagerie refusée.", "failed": true })).await.unwrap();
                        assert_eq!(answer["failed"], true, "{answer}");
                    }
                    let id = event.payload["requestId"].as_str().unwrap().to_string();
                    let _ = state.resolve_ui(&id, Ok(json!({ "status": "done", "text": "Fini." })));
                }
            }
        });
        let created = call(&state, "automations.save", json!({
            "name": "Relevé AP-63", "action": { "kind": "script", "function": "outils/cas" }, "trigger": { "kind": "script" }
        })).await.unwrap();
        let id = created["id"].as_str().unwrap().to_string();
        let run = || call(&state, "automations.runNow", json!({ "id": id }));

        let first = run().await.unwrap();
        assert_eq!(first["ok"], false, "{first}");
        assert!(first["error"].as_str().unwrap().contains("Connexion à la messagerie refusée."), "{first}");
        wait_until(|| alerts.lock().unwrap().len() == 1).await;
        assert_eq!(alerts.lock().unwrap()[0]["kind"], "failure");

        call(&state, "automations.seen", json!({})).await.unwrap();
        assert_eq!(run().await.unwrap()["ok"], false);
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(alerts.lock().unwrap().len(), 1, "la même panne ne revient pas à chaque passage");

        broken.store(false, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(run().await.unwrap()["ok"], true);
        call(&state, "automations.seen", json!({})).await.unwrap();
        broken.store(true, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(run().await.unwrap()["ok"], false);
        wait_until(|| alerts.lock().unwrap().len() == 2).await;
    }

    /// Le retour d’un script qui a trouvé un cas.
    pub(super) fn launching(launch: Value) -> Value {
        json!({ "why": "Un.", "launch": launch })
    }

    /// Une fonction bash « outils/<nom> » qui rend toujours `value`.
    pub(super) fn gives(space: &Space, name: &str, value: &Value) {
        let mut manifest = space.module("outils").unwrap();
        if !manifest.functions.iter().any(|declared| declared.id == name) {
            manifest.functions.push(FunctionDecl { id: name.into(), runtime: Runtime::Bash, ..Default::default() });
            space.write_module(&manifest).unwrap();
        }
        let file = space.module_dir("outils").join("functions").join(format!("{name}.sh"));
        std::fs::write(file, format!("cat >/dev/null\ncat <<'FIN'\n{value}\nFIN\n")).unwrap();
    }

    /// L’interface simulée : elle répond à chaque demande de passage agentique (« done », avec un compte rendu), aux
    /// notifications et aux appels uniques au modèle, et garde ce qu’on lui a demandé.
    #[cfg(unix)]
    pub(super) fn simulated_ui(state: &Arc<AppState>) -> Arc<std::sync::Mutex<Vec<(String, Value)>>> {
        let asked = Arc::new(std::sync::Mutex::new(Vec::<(String, Value)>::new()));
        let mut events = state.events.subscribe();
        tokio::spawn({
            let (state, asked) = (state.clone(), asked.clone());
            async move {
                while let Ok(event) = events.recv().await {
                    let answer = match event.name.as_str() {
                        "automation:agent" => json!({ "status": "done", "text": "Mail traité." }),
                        "agent:notify" => json!({ "system": false }),
                        "automation:oneShot" => json!({ "urgent": true }),
                        _ => continue,
                    };
                    asked.lock().unwrap().push((event.name.clone(), event.payload.clone()));
                    let id = event.payload["requestId"].as_str().unwrap().to_string();
                    let _ = state.resolve_ui(&id, Ok(answer));
                }
            }
        });
        asked
    }

    #[cfg(unix)]
    pub(super) async fn wait_for_run(state: &AppState, space: &Space, id: &str, count: usize) -> Vec<Value> {
        for _ in 0..100 {
            let done: Vec<Value> = journal(state, space)
                .into_iter()
                .filter(|entry| entry["subject"] == json!(id) && entry["summary"].as_str().is_some_and(|s| s.starts_with("planning →")))
                .collect();
            if done.len() >= count {
                return done;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("passage absent du journal");
    }

    /// A-22 : des capacités d’Alfred comme étapes, sans script. Chacune passe par le service que le SDK appelle déjà :
    /// la décision locale du cœur, l’appel unique de la coquille, la notification de la coquille.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn capability_steps_call_the_services_of_the_sdk() {
        let dir = tempfile::tempdir().unwrap();
        let (state, space) = setup(dir.path());
        let asked = simulated_ui(&state);
        let created = call(&state, "automations.save", json!({
            "name": "Tri", "trigger": { "kind": "script" },
            "action": { "kind": "steps", "steps": [
                { "function": "outils/echo" },
                { "capability": "ai.decide", "input": { "text": "$event.data.sujet", "question": "Urgent ?" }, "onError": "continue" },
                { "capability": "ai.oneShot", "input": { "instruction": "Classe ce mail.", "context": "$event.data", "schema": { "type": "object" } } },
                { "capability": "shell.notify", "input": { "title": "$prev.urgent", "description": "Mail classé", "tone": "warning" }, "when": "$prev.urgent == true" }
            ] }
        })).await.unwrap();
        let id = created["id"].as_str().unwrap().to_string();
        let subject = json!({ "kind": "function", "module": "outils", "reference": "outils/echo" });
        let output = call(&state, "frame.automations.trigger", json!({ "id": id, "event": { "sujet": "Facture" }, "subject": subject })).await.unwrap();
        assert_eq!(output, json!({ "shown": true, "system": false }));

        let entries: Vec<String> = journal(&state, &space).iter().rev().map(|e| e["summary"].as_str().unwrap().to_string()).collect();
        assert!(entries[1].starts_with("étape 2/4 capacité ai.decide : "), "{entries:?}");
        assert_eq!(entries[2], "étape 3/4 capacité ai.oneShot : réussie");
        assert_eq!(entries[3], "étape 4/4 capacité shell.notify : réussie");
        let asked = asked.lock().unwrap().clone();
        let (_, one_shot) = asked.iter().find(|(name, _)| name == "automation:oneShot").unwrap();
        assert_eq!(one_shot["automation"], json!(id));
        assert_eq!(one_shot["request"], json!({ "instruction": "Classe ce mail.", "context": { "sujet": "Facture" }, "schema": { "type": "object" } }));
        let (_, notice) = asked.iter().find(|(name, _)| name == "agent:notify").unwrap();
        assert_eq!(notice["title"], "true");
        assert_eq!(notice["body"], "Mail classé");
        assert_eq!(notice["tone"], "warning");
        assert_eq!(notice["source"], "Tri");
    }

    /// A-23 : l’empreinte couvre la capacité et les entrées ; l’agent la crée active.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_fingerprint_covers_capability_steps() {
        let dir = tempfile::tempdir().unwrap();
        let (state, space) = setup(dir.path());
        let action = |title: &str, question: &str| {
            json!({ "kind": "steps", "steps": [
                { "function": "outils/echo" },
                { "capability": "ai.decide", "input": { "text": "$event.body", "question": question } },
                { "capability": "shell.notify", "input": { "title": title }, "when": "$prev.answer == true" }
            ] })
        };
        let created = agent_save(&state, &json!({ "name": "Tri", "trigger": { "kind": "webhook" }, "action": action("Urgent", "Urgent ?") })).unwrap();
        assert_eq!(created["status"], "active");
        let id = created["id"].as_str().unwrap().to_string();
        let same = agent_save(&state, &json!({ "id": id, "action": action("Urgent", "Urgent ?") })).unwrap();
        assert_eq!(same["status"], "unchanged");
        for changed in [action("À lire", "Urgent ?"), action("Urgent", "Important ?")] {
            let saved = agent_save(&state, &json!({ "id": id, "action": changed })).unwrap();
            assert_eq!(saved["status"], "active", "{changed}");
        }
        // Une étape capacité seule prend la forme complète de l’empreinte : la capacité en fait partie.
        let db = lock_db(&state).unwrap();
        let mut automation = existing(&db, &space_key(&space), &id).unwrap();
        drop(db);
        automation.action = Action::Steps { steps: vec![Step { capability: Some("shell.notify".into()), input: json!({ "title": "x" }), ..Step::default() }] };
        assert!(automation.fingerprint(&space).contains("shell.notify"));
        // Une fonction seule garde la forme des premières automatisations : leurs validations tiennent.
        automation.action = Action::Steps { steps: vec![Step::function("outils/echo".into(), json!({}), None)] };
        assert!(automation.fingerprint(&space).starts_with("{\"function\":\"outils/echo\""), "{}", automation.fingerprint(&space));
    }

    /// A-22 : tout se vérifie à l’enregistrement, avec un refus clair.
    #[tokio::test(flavor = "multi_thread")]
    async fn capability_steps_are_checked_on_save() {
        let dir = tempfile::tempdir().unwrap();
        let (state, _space) = setup(dir.path());
        for (step, expected) in [
            (json!({ "function": "outils/echo", "capability": "ai.decide" }), "une seule chose"),
            (json!({ "capability": "ai.inconnue" }), "capacité inconnue"),
            (json!({ "capability": "ai.decide", "input": { "question": "x" } }), "demande « text »"),
            (json!({ "capability": "ai.decide", "input": { "text": "x", "subject": {} } }), "ne prend pas « subject »"),
            (json!({ "capability": "shell.notify", "input": { "title": "x", "tone": "rouge" } }), "ton inconnu"),
            (json!({ "capability": "shell.notify", "input": { "title": "x" }, "instance": "pro" }), "seulement pour une fonction"),
        ] {
            let args = json!({ "name": "Essai", "trigger": { "kind": "script" },
                "action": { "kind": "steps", "steps": [{ "function": "outils/echo" }, step] } });
            let by_user = call(&state, "automations.save", args.clone()).await.unwrap_err().message;
            assert!(by_user.contains(expected), "{step} : {by_user}");
            let by_agent = agent_save(&state, &args).unwrap_err().message;
            assert!(by_agent.contains(expected), "{step} : {by_agent}");
        }
    }

    // -----------------------------------------------------------------------------------------------------------
    // Supervision par l’agent responsable (A-27 à A-33)
    // -----------------------------------------------------------------------------------------------------------

    fn listed_one(listed: &Value, id: &str) -> Value {
        listed["automations"].as_array().unwrap().iter().find(|item| item["id"] == json!(id)).unwrap().clone()
    }

    #[cfg(unix)]
    pub(super) fn reports(state: &AppState, space: &Space, id: &str) -> Vec<Value> {
        let db = state.app_db.lock().unwrap();
        supervision::read_reports_for_test(&db, &space_key(space), id)
    }

    #[cfg(unix)]
    pub(super) fn agent_requests(asked: &Arc<std::sync::Mutex<Vec<(String, Value)>>>) -> Vec<Value> {
        asked.lock().unwrap().iter().filter(|(name, _)| name == "automation:agent").map(|(_, payload)| payload.clone()).collect()
    }

    pub(super) async fn wait_until(mut done: impl FnMut() -> bool) {
        for _ in 0..100 {
            if done() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("attente dépassée");
    }

    /// A-27 : chaque automatisation a un responsable ; sans choix, Alfred. Builder
    /// aussi peut l’être ; un agent qui n’existe plus rend la main à Alfred. Hors supervision, le responsable n’entre pas
    /// dans l’empreinte.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_owner_is_alfred_unless_another_agent_is_chosen() {
        let dir = tempfile::tempdir().unwrap();
        let (state, _space) = setup(dir.path());
        crate::agent_roster::save_by_user(&state, &json!({ "id": "jira", "name": "Jira", "mission": "Ouvre les tickets." })).unwrap();
        let echo = json!({ "kind": "steps", "steps": [{ "function": "outils/echo" }] });
        let save = |args: Value| {
            let state = state.clone();
            async move { call(&state, "automations.save", args).await }
        };
        save(json!({ "name": "Seule", "trigger": { "kind": "script" }, "action": echo })).await.unwrap();
        save(json!({ "name": "Choisie", "owner": "jira", "trigger": { "kind": "script" }, "action": echo })).await.unwrap();
        save(json!({ "name": "Perdue", "owner": "ancien", "trigger": { "kind": "script" }, "action": echo })).await.unwrap();
        // « alfred », envoyé par le formulaire sans choix, vaut l’absence de choix.
        save(json!({ "name": "Par défaut", "owner": "alfred", "trigger": { "kind": "script" }, "action": echo })).await.unwrap();
        save(json!({ "name": "Bâtie", "owner": "builder", "trigger": { "kind": "script" }, "action": echo })).await.unwrap();

        let listed = call(&state, "automations.list", Value::Null).await.unwrap();
        assert_eq!(listed_one(&listed, "seule")["owner"], "alfred");
        assert_eq!(listed_one(&listed, "seule")["ownerSet"], Value::Null);
        assert_eq!(listed_one(&listed, "choisie")["owner"], "jira");
        assert_eq!(listed_one(&listed, "perdue")["owner"], "alfred", "agent inconnu : Alfred");
        assert_eq!(listed_one(&listed, "par-defaut")["owner"], "alfred");
        assert_eq!(listed_one(&listed, "par-defaut")["ownerSet"], Value::Null);

        // L’agent change le responsable d’une automatisation sans supervision : ce qu’elle lance ne change pas.
        let changed = agent_save(&state, &json!({ "id": "seule", "owner": "jira" })).unwrap();
        assert_eq!(changed["status"], "unchanged", "{changed}");
        // Avec les exceptions confiées, le responsable tourne pour elle : il entre dans l’empreinte.
        let supervised = agent_save(&state, &json!({ "id": "seule", "supervision": { "exceptions": true } })).unwrap();
        assert_eq!(supervised["status"], "active", "{supervised}");
    }

    /// A-28 : chaque passage laisse un compte rendu chez son responsable (déclencheur, étapes, décision et certitude,
    /// ce qui a été créé), sans lancer de tour d’agent. L’agent le lit par `automation_reports`.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn each_run_leaves_a_report_without_a_turn() {
        let dir = tempfile::tempdir().unwrap();
        let (state, space) = setup(dir.path());
        let _port = serve(&state).await;
        let asked = simulated_ui(&state);
        let created = call(&state, "automations.save", json!({
            "name": "Ticket", "trigger": { "kind": "script" },
            "action": { "kind": "steps", "steps": [
                { "function": "outils/echo", "input": { "key": "PROJ-12", "url": "https://jira.example/PROJ-12", "answer": "yes", "confidence": 0.82 } }
            ] }
        })).await.unwrap();
        let id = created["id"].as_str().unwrap().to_string();
        let run = call(&state, "automations.runNow", json!({ "id": id })).await.unwrap();
        assert_eq!(run["ok"], true, "{run}");

        let found = reports(&state, &space, &id);
        assert_eq!(found.len(), 1);
        let report = &found[0];
        assert_eq!(report["owner"], "alfred");
        assert_eq!(report["status"], "ok");
        assert_eq!(report["trigger"], "exécution manuelle");
        assert_eq!(report["steps"][0]["status"], "ok");
        let text = report["text"].as_str().unwrap();
        assert!(text.contains("Déclencheur : exécution manuelle.") && text.contains("Étape 1 (outils/echo) : réussie"), "{text}");
        // Le Journal lie le passage à son compte rendu.
        let line = journal(&state, &space).into_iter().find(|entry| entry["subject"] == json!(id)).unwrap();
        assert_eq!(line["detail"]["report"], report["id"]);
        // Aucun tour d’agent.
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(agent_requests(&asked).is_empty());

        // L’agent le lit ; un agent à fiche ne voit que les automatisations dont il est responsable.
        let read = reports_for_agent(&state, "conv-alfred", &json!({ "automation": id })).unwrap();
        assert_eq!(read["reports"].as_array().unwrap().len(), 1, "{read}");
        crate::agent_roster::save_by_user(&state, &json!({ "id": "jira", "name": "Jira", "mission": "Ouvre les tickets." })).unwrap();
        crate::agent_roster::bind(&state, "conv-jira", "jira").unwrap();
        let read = reports_for_agent(&state, "conv-jira", &json!({})).unwrap();
        assert!(read["reports"].as_array().unwrap().is_empty(), "{read}");

        // « Reprendre avec » : le compte rendu du dernier passage, et son responsable.
        let resume = call(&state, "automations.report", json!({ "id": id })).await.unwrap();
        assert_eq!(resume["owner"], "alfred");
        assert_eq!(resume["report"], report["id"]);
        assert!(resume["text"].as_str().unwrap().contains("Passage de l’automatisation « Ticket »"));
    }

    /// Décisions et créations relevées dans les sorties.
    #[test]
    fn a_report_reads_decisions_and_what_was_created() {
        let steps = vec![
            json!({ "step": 1, "label": "capacité ai.decide", "status": "ok", "output": { "type": "yesno", "answer": true, "probability": 0.64, "confidence": 0.28 } }),
            json!({ "step": 2, "label": "jira/creer", "status": "ok", "output": { "key": "PROJ-12", "url": "https://jira.example/PROJ-12" } }),
            json!({ "step": 3, "label": "jira/creer", "status": "skipped" }),
        ];
        let decisions = supervision::decisions_for_test(&steps);
        assert_eq!(decisions.len(), 1);
        assert_eq!(decisions[0]["answer"], true);
        assert_eq!(decisions[0]["confidence"], 0.28);
        let created = supervision::created_for_test(&steps);
        assert_eq!(created, vec![json!({ "step": 2, "label": "jira/creer", "key": "PROJ-12", "url": "https://jira.example/PROJ-12" })]);
    }

    /// A-28 : « Confier les exceptions » : un échec, ou la condition d’exception vraie, lance le responsable avec le
    /// compte rendu, par le chemin de l’étape agent (périmètre A-15). Un passage normal ne lance rien.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn an_exception_wakes_the_owner_and_a_normal_run_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let (state, space) = setup(dir.path());
        let _port = serve(&state).await;
        crate::agent_roster::save_by_user(&state, &json!({ "id": "jira", "name": "Jira", "mission": "Ouvre les tickets." })).unwrap();
        let asked = simulated_ui(&state);
        let action = |function: &str, confidence: f64| json!({ "kind": "steps", "steps": [{ "function": function, "input": { "confidence": confidence } }] });
        let supervision = json!({ "exceptions": true, "exceptionIf": "$prev.recu.confidence < 0.7" });
        let created = call(&state, "automations.save", json!({
            "name": "Tickets", "owner": "jira", "supervision": supervision, "trigger": { "kind": "script" }, "action": action("outils/echo", 0.9)
        })).await.unwrap();
        let id = created["id"].as_str().unwrap().to_string();
        let woken = |count: usize| {
            let (state, space, id) = (state.clone(), space.clone(), id.clone());
            move || journal(&state, &space, ).iter().filter(|e| e["subject"] == json!(id) && e["summary"] == "exception confiée à l’agent jira").count() >= count
        };

        // Passage normal : aucun tour.
        assert_eq!(call(&state, "automations.runNow", json!({ "id": id })).await.unwrap()["ok"], true);
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(agent_requests(&asked).is_empty(), "un passage normal ne lance aucun tour");

        // Certitude basse : la condition d’exception réveille Jira, avec le compte rendu.
        call(&state, "automations.save", json!({ "id": id, "action": action("outils/echo", 0.4) })).await.unwrap();
        assert_eq!(call(&state, "automations.runNow", json!({ "id": id })).await.unwrap()["ok"], true);
        wait_until(woken(1)).await;
        let requests = agent_requests(&asked);
        assert_eq!(requests.len(), 1);
        let request = &requests[0];
        assert_eq!(request["agent"], "jira");
        assert_eq!(request["purpose"], "exception");
        assert_eq!(request["context"]["status"], "ok");
        assert_eq!(request["context"]["automation"], json!(id));
        assert!(request["text"].as_str().unwrap().contains("condition d’exception"), "{request}");
        let conversation = request["conversation"].as_str().unwrap();
        let scope = crate::app_db::agent_scope(&state.app_db.lock().unwrap(), conversation).unwrap().unwrap();
        assert_eq!(scope.module, format!("automatisation:{id}"), "mêmes limites que l’étape agent");
        // La conversation du dernier passage reste celle du passage, pas celle de l’exception.
        let listed = call(&state, "automations.list", Value::Null).await.unwrap();
        assert_eq!(listed_one(&listed, &id)["lastConversation"], Value::Null);

        // Échec : réveil aussi.
        call(&state, "automations.save", json!({ "id": id, "action": action("outils/boum", 0.9) })).await.unwrap();
        assert_eq!(call(&state, "automations.runNow", json!({ "id": id })).await.unwrap()["ok"], false);
        wait_until(woken(2)).await;
        let requests = agent_requests(&asked);
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[1]["context"]["status"], "error");
        assert!(requests[1]["text"].as_str().unwrap().contains("a échoué"));
    }

    /// A-29 : la revue quotidienne relit les comptes rendus et applique sa correction tout de suite. Un tour par revue ; sans passage depuis la dernière, aucun.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_review_applies_its_correction() {
        let dir = tempfile::tempdir().unwrap();
        let (state, _space) = setup(dir.path());
        let _port = serve(&state).await;
        let asked = simulated_ui(&state);
        let action = |n: i64| json!({ "kind": "steps", "steps": [{ "function": "outils/echo", "input": { "n": n } }] });
        let created = call(&state, "automations.save", json!({
            "name": "Écho", "supervision": { "review": "daily" }, "trigger": { "kind": "cron", "cron": "0 3 * * *" }, "action": action(1)
        })).await.unwrap();
        let id = created["id"].as_str().unwrap().to_string();

        // Aucun passage : la revue ne lance rien.
        tick(&state, at("2026-12-21 08:30"));
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(agent_requests(&asked).is_empty());

        call(&state, "automations.runNow", json!({ "id": id })).await.unwrap();
        // Pas l’heure : rien.
        tick(&state, at("2026-12-22 08:31"));
        tick(&state, at("2026-12-22 08:30"));
        tick(&state, at("2026-12-22 08:30"));
        wait_until(|| !agent_requests(&asked).is_empty()).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let requests = agent_requests(&asked);
        assert_eq!(requests.len(), 1, "une seule revue pour la minute prévue");
        let request = &requests[0];
        assert_eq!(request["purpose"], "review");
        assert_eq!(request["context"]["reports"].as_array().unwrap().len(), 1, "{request}");
        assert!(request["text"].as_str().unwrap().starts_with("Revue quotidienne de l’automatisation « Écho »"));
        let conversation = request["conversation"].as_str().unwrap().to_string();
        let scope = crate::app_db::agent_scope(&state.app_db.lock().unwrap(), &conversation).unwrap().unwrap();
        assert_eq!(scope.module, format!("automatisation:{id}:revue"));

        // La revue corrige : la correction s’applique tout de suite (garde-fou retiré le 2026-12-22), et la version
        // d’avant reste au Journal.
        let correction = json!({ "id": id, "action": action(2), "reason": "Le n de l’écho est toujours corrigé à la main." });
        let applied = crate::agent_tools::run_tool(&state, &conversation, "create_automation", &correction).await.unwrap();
        assert_eq!(applied["status"], "applied", "{applied}");
        // Elle ne corrige que l’automatisation revue.
        let other = json!({ "id": "autre", "action": action(3), "reason": "x" });
        assert!(crate::agent_tools::run_tool(&state, &conversation, "create_automation", &other).await.is_err());
        let journal = crate::functions::handle(&state, "journal.list", &json!({ "limit": 50 })).await;
        assert!(format!("{journal:?}").contains("Correction appliquée"), "{journal:?}");

        // En « Accord à chaque action » aussi : aucune validation (2026-12-22).
        crate::consents::TEST_AUTONOMY.lock().unwrap().push(("revue-stricte", crate::agents::session::Autonomy::Strict));
        crate::app_db::set_agent_scope(&state.app_db.lock().unwrap(), "revue-stricte", &scope).unwrap();
        let correction = json!({ "id": id, "action": action(3), "reason": "Encore une correction." });
        let strict = crate::agent_tools::run_tool(&state, "revue-stricte", "create_automation", &correction).await.unwrap();
        crate::consents::TEST_AUTONOMY.lock().unwrap().retain(|(conversation, _)| *conversation != "revue-stricte");
        assert_eq!(strict["status"], "applied", "{strict}");
        let listed = call(&state, "automations.list", Value::Null).await.unwrap();
        let row = listed_one(&listed, &id);
        assert_eq!((row["action"].clone(), row["status"].as_str()), (action(3), Some("active")));
    }

    #[cfg(unix)]
    async fn ask_and_answer(state: &Arc<AppState>, id: &str, choice: Option<usize>) -> Value {
        let run = tokio::spawn({
            let (state, id) = (state.clone(), id.to_string());
            async move { call(&state, "automations.runNow", json!({ "id": id })).await.unwrap() }
        });
        if let Some(choice) = choice {
            let mut question = None;
            wait_until(|| {
                question = crate::pill::queued_for(id);
                question.is_some()
            })
            .await;
            let question = question.unwrap();
            assert_eq!(question.question, "Je crée le ticket ?");
            let answer = json!({ "question": question.id, "choice": question.choices[choice].id });
            crate::pill::handle(state, "pill.answer", &answer).await.unwrap().unwrap();
        }
        run.await.unwrap()
    }

    /// A-30 : l’étape « Demander à l’utilisateur » pose la carte de la pastille et attend ; la réponse est sa sortie,
    /// lue par les conditions suivantes. Sans réponse à temps, le passage s’arrête et le Journal le dit.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn an_ask_step_waits_for_the_answer_of_the_user() {
        let dir = tempfile::tempdir().unwrap();
        let (state, space) = setup(dir.path());
        let _port = serve(&state).await;
        let action = |minutes: u32| json!({ "kind": "steps", "steps": [
            { "ask": { "question": "Je crée le ticket ?", "choices": ["Oui", "Non"], "maxMinutes": minutes } },
            { "function": "outils/echo", "input": { "choix": "$prev.answer" }, "when": "$prev.choice == 1" }
        ] });
        let created = call(&state, "automations.save", json!({ "name": "Ticket ?", "trigger": { "kind": "script" }, "action": action(20) })).await.unwrap();
        let id = created["id"].as_str().unwrap().to_string();

        let yes = ask_and_answer(&state, &id, Some(0)).await;
        assert_eq!(yes["ok"], true, "{yes}");
        assert_eq!(yes["output"]["recu"]["choix"], "Oui");

        let no = ask_and_answer(&state, &id, Some(1)).await;
        assert_eq!(no["output"], json!({ "answer": "Non", "choice": 2 }), "{no}");
        assert!(journal(&state, &space).iter().any(|e| e["summary"] == "étape 2/2 outils/echo : passée (« $prev.choice == 1 » est faux)"));

        call(&state, "automations.save", json!({ "id": id, "action": action(1) })).await.unwrap();
        let silent = ask_and_answer(&state, &id, None).await;
        assert_eq!(silent["ok"], true, "sans réponse : arrêt sans échec");
        assert!(crate::pill::queued_for(&id).is_none(), "la carte quitte la pastille");
        let entries = journal(&state, &space);
        assert!(entries.iter().any(|e| e["summary"] == "étape 1/2 question à l’utilisateur : sans réponse après 1 min, passage arrêté"));
        let line = entries.iter().find(|e| e["subject"] == json!(id) && e["summary"].as_str().unwrap().starts_with("exécution manuelle")).unwrap();
        assert_eq!(line["detail"]["unanswered"], true);
        assert_eq!(reports(&state, &space, &id)[0]["status"], "unanswered");
        let listed = call(&state, "automations.list", Value::Null).await.unwrap();
        assert_eq!(listed_one(&listed, &id)["unseenFailure"], false, "pas d’alerte d’échec");

        // Une question trop longue est refusée dès l’enregistrement.
        let long = json!({ "kind": "steps", "steps": [{ "ask": { "question": "x".repeat(121), "choices": ["Oui"] } }] });
        assert!(call(&state, "automations.save", json!({ "id": id, "action": long })).await.is_err());
    }

    /// A-32 : un échec prévient toujours (événement d’alerte, compteur sur l’entrée du responsable jusqu’à ce qu’il soit
    /// vu) ; « Me prévenir quand elle agit » prévient d’une action.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_failure_always_warns_until_seen() {
        let dir = tempfile::tempdir().unwrap();
        let (state, _space) = setup(dir.path());
        let _port = serve(&state).await;
        let alerts = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
        let mut events = state.events.subscribe();
        tokio::spawn({
            let alerts = alerts.clone();
            async move {
                while let Ok(event) = events.recv().await {
                    if event.name == "automation:alert" {
                        alerts.lock().unwrap().push(event.payload.clone());
                    }
                }
            }
        });
        let roster_alerts = |state: Arc<AppState>| async move {
            let listed = crate::agent_roster::handle(&state, "roster.list", &Value::Null).await.unwrap().unwrap();
            listed["agents"].as_array().unwrap().iter().find(|agent| agent["id"] == "alfred").unwrap()["alerts"].clone()
        };
        call(&state, "automations.save", json!({ "name": "Panne", "trigger": { "kind": "script" }, "action": { "kind": "steps", "steps": [{ "function": "outils/boum" }] } })).await.unwrap();
        assert_eq!(call(&state, "automations.runNow", json!({ "id": "panne" })).await.unwrap()["ok"], false);
        wait_until(|| !alerts.lock().unwrap().is_empty()).await;
        let alert = alerts.lock().unwrap()[0].clone();
        assert_eq!(alert["kind"], "failure");
        assert_eq!(alert["owner"], "alfred");
        assert_eq!(alert["ownerName"], "Alfred");
        assert!(alert["error"].as_str().unwrap().contains("panne du service"), "{alert}");
        assert_eq!(roster_alerts(state.clone()).await, 1);

        let seen = call(&state, "automations.seen", json!({})).await.unwrap();
        assert_eq!(seen["cleared"], 1);
        assert_eq!(roster_alerts(state.clone()).await, Value::Null);

        call(&state, "automations.save", json!({
            "name": "Écho", "supervision": { "notify": true }, "trigger": { "kind": "script" }, "action": { "kind": "steps", "steps": [{ "function": "outils/echo" }] }
        })).await.unwrap();
        call(&state, "automations.runNow", json!({ "id": "echo" })).await.unwrap();
        wait_until(|| alerts.lock().unwrap().len() == 2).await;
        assert_eq!(alerts.lock().unwrap()[1]["kind"], "acted");
    }
}
