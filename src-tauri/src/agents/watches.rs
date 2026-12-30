//! Suivis : relancer une conversation d’agent quand un événement de module arrive (fin d’une CI, d’une
//! automatisation…), sur le modèle de l’ADR 0018 de OneApp.
//!
//! Un suivi attend `module/evenement`, éventuellement filtré par `match` (chaque clé doit valoir la même chose dans
//! le contenu de l’événement), jusqu’à une échéance. Il est gardé dans la base de l’espace : il survit à une
//! fermeture d’Alfred, et un événement publié pendant la fermeture est vu au retour (la file des livraisons le
//! garde). Quand l’événement arrive, ou à l’échéance, le suivi passe à « déclenché » ; l’interface dépose alors un
//! message dans la conversation, qui la relance, puis le marque « livré ». Une seule relance par suivi.
//!
//! Une commande lancée en arrière-plan par un agent y laisse aussi une trace (AP-151) : « en cours » tant que sa session
//! vit, effacée quand elle finit. Morte avec sa session sans que l’utilisateur l’ait demandé (session fermée, harnais
//! arrêté, Alfred fermé ou tué, autre espace), elle se déclenche avec la raison « perdu » : l’agent est relancé. La
//! trace « en cours » ne se montre nulle part. Voir `docs/agents-et-pastille.md`, AP-151.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use super::event::{AgentTask, TaskKind};
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::space::Space;
use crate::kernel::state::AppState;

/// Échéance par défaut et maximale d’un suivi.
const DEFAULT_MINUTES: i64 = 60;
const MAX_MINUTES: i64 = 7 * 24 * 60;

fn open(space: &Space) -> AppResult<Connection> {
    let db = space.open_database()?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS _alfred_agent_watches (
           id TEXT PRIMARY KEY, conversation TEXT NOT NULL, event TEXT NOT NULL, filter TEXT NOT NULL,
           label TEXT NOT NULL, deadline INTEGER NOT NULL, status TEXT NOT NULL, reason TEXT, payload TEXT,
           created_at INTEGER NOT NULL, fired_at INTEGER);
         CREATE INDEX IF NOT EXISTS _alfred_agent_watches_event ON _alfred_agent_watches (status, event);",
    )?;
    Ok(db)
}

/// Le contenu de l’événement correspond-il au filtre ? Chaque clé du filtre doit valoir la même chose.
pub fn matches(filter: &Value, payload: &Value) -> bool {
    match filter.as_object() {
        None => true,
        Some(filter) => filter.iter().all(|(key, expected)| payload.get(key) == Some(expected)),
    }
}

fn valid_event(event: &str) -> bool {
    event.split_once('/').is_some_and(|(module, id)| crate::kernel::space::valid_id(module) && crate::kernel::space::valid_id(id))
}

fn row(row: &rusqlite::Row) -> rusqlite::Result<Value> {
    let payload: Option<String> = row.get(8)?;
    Ok(json!({
        "id": row.get::<_, String>(0)?,
        "conversation": row.get::<_, String>(1)?,
        "event": row.get::<_, String>(2)?,
        "match": serde_json::from_str::<Value>(&row.get::<_, String>(3)?).unwrap_or(Value::Null),
        "label": row.get::<_, String>(4)?,
        "deadline": row.get::<_, i64>(5)?,
        "status": row.get::<_, String>(6)?,
        "reason": row.get::<_, Option<String>>(7)?,
        "payload": payload.and_then(|text| serde_json::from_str::<Value>(&text).ok()),
        "createdAt": row.get::<_, i64>(9)?,
    }))
}

const COLUMNS: &str = "id, conversation, event, filter, label, deadline, status, reason, payload, created_at";

/// Crée un suivi ; rend sa description.
pub fn create(state: &AppState, conversation: &str, args: &Value) -> AppResult<Value> {
    let event: String = arg(args, "event")?;
    if !valid_event(&event) {
        return Err(AppError::new("L’événement à attendre s’écrit « module/evenement »."));
    }
    let filter: Value = opt_arg(args, "match")?.unwrap_or(Value::Null);
    if !(filter.is_null() || filter.is_object()) {
        return Err(AppError::new("`match` est un objet : chaque clé doit valoir la même chose dans l’événement."));
    }
    let minutes = opt_arg::<i64>(args, "timeoutMinutes")?.unwrap_or(DEFAULT_MINUTES);
    if !(1..=MAX_MINUTES).contains(&minutes) {
        return Err(AppError::new("L’échéance d’un suivi va d’une minute à sept jours."));
    }
    let label = opt_arg::<String>(args, "label")?
        .map(|label| label.trim().chars().take(120).collect::<String>())
        .filter(|label| !label.is_empty())
        .unwrap_or_else(|| event.clone());
    let space = state.space()?;
    let db = open(&space)?;
    let id = uuid::Uuid::new_v4().to_string();
    let now = crate::kernel::clock::now_millis();
    db.execute(
        "INSERT INTO _alfred_agent_watches (id, conversation, event, filter, label, deadline, status, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'waiting', ?7)",
        params![id, conversation, event, filter.to_string(), label, now + minutes * 60_000, now],
    )?;
    state.emit("agent:watches", json!({ "conversation": conversation }));
    get(&db, &id)?.ok_or_else(|| AppError::new("Le suivi n’a pas pu être enregistré."))
}

fn get(db: &Connection, id: &str) -> AppResult<Option<Value>> {
    Ok(db.query_row(&format!("SELECT {COLUMNS} FROM _alfred_agent_watches WHERE id = ?1"), [id], row).optional()?)
}

/// Suivis d’une conversation encore utiles à montrer : en attente, ou déclenchés sans être livrés.
pub fn list(state: &AppState, conversation: Option<&str>) -> AppResult<Vec<Value>> {
    let db = open(&state.space()?)?;
    let mut statement = db.prepare(&format!(
        "SELECT {COLUMNS} FROM _alfred_agent_watches WHERE status IN ('waiting', 'fired') AND (?1 IS NULL OR conversation = ?1) ORDER BY created_at"
    ))?;
    let rows = statement.query_map(params![conversation], row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Annule un suivi en attente ; avec `conversation`, seulement s’il lui appartient.
pub fn cancel(state: &AppState, id: &str, conversation: Option<&str>) -> AppResult<()> {
    let db = open(&state.space()?)?;
    let changed = db.execute(
        "UPDATE _alfred_agent_watches SET status = 'cancelled' WHERE id = ?1 AND status = 'waiting' AND (?2 IS NULL OR conversation = ?2)",
        params![id, conversation],
    )?;
    if changed == 0 {
        return Err(AppError::new("Ce suivi n’attend plus rien."));
    }
    state.emit("agent:watches", json!({}));
    Ok(())
}

/// Événement des traces de commandes de fond : aucun module ne le publie.
const COMMAND: &str = "alfred/commande";
/// Début des identifiants de ces traces : l’interface reconnaît la relance d’un suivi perdu (`LOST_TURN`).
const LOST_PREFIX: &str = "lost-";
/// Commande gardée dans une trace : ses premiers caractères.
const MAX_COMMAND: usize = 500;

/// Traces dont la commande vit dans une session de cette instance.
static HELD: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);

/// Cette exécution d’Alfred, notée dans chaque trace.
fn instance() -> &'static str {
    static INSTANCE: LazyLock<String> = LazyLock::new(|| uuid::Uuid::new_v4().simple().to_string());
    &INSTANCE
}

fn held(change: impl FnOnce(&mut HashSet<String>)) {
    if let Ok(mut held) = HELD.lock() {
        change(&mut held);
    }
}

/// Sort des commandes de fond d’une session qui se ferme.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Fate {
    /// L’utilisateur n’a rien demandé : l’agent est relancé.
    Lost,
    /// Arrêtées par lui (« Arrêter », archivage, suppression) : rien ne relance.
    Drop,
    /// Alfred se ferme ou change d’espace : la relance attend la réouverture.
    Later,
}

#[derive(Default)]
struct Traces {
    /// Tâche du harnais → sa trace.
    running: HashMap<String, String>,
    /// La session se ferme : ce que ses tâches disent encore ne compte plus.
    ended: bool,
}

/// Commandes de fond d’une session, dans l’espace où elle a été ouverte.
pub struct Follow {
    space: Space,
    conversation: String,
    traces: Mutex<Traces>,
}

impl Follow {
    pub fn new(space: Space, conversation: String) -> Self {
        Self { space, conversation, traces: Default::default() }
    }

    /// Une tâche du harnais a changé : une commande de fond qui commence laisse une trace, sa fin l’efface.
    pub fn task(&self, task: &AgentTask) {
        if task.kind != TaskKind::Command {
            return;
        }
        let Ok(mut traces) = self.traces.lock() else { return };
        if traces.ended {
            return;
        }
        let result = if task.status.finished() {
            match traces.running.remove(&task.task_id) {
                Some(id) => forget_traces(&self.space, &[id]),
                None => Ok(()),
            }
        } else if task.background && !traces.running.contains_key(&task.task_id) {
            let id = format!("{LOST_PREFIX}{}", uuid::Uuid::new_v4().simple());
            traces.running.insert(task.task_id.clone(), id.clone());
            track(&self.space, &id, &self.conversation, task)
        } else {
            Ok(())
        };
        if let Err(error) = result {
            log::error!("suivi d’une commande de fond non enregistré : {error}");
        }
    }

    /// La session se ferme, `cause` : `closed` (fermée) ou `exited` (le harnais s’est arrêté).
    pub fn end(&self, state: &AppState, fate: Fate, cause: &str) {
        let Ok(mut traces) = self.traces.lock() else { return };
        traces.ended = true;
        let ids: Vec<String> = traces.running.drain().map(|(_, id)| id).collect();
        if ids.is_empty() {
            return;
        }
        let result = match fate {
            Fate::Drop => forget_traces(&self.space, &ids),
            Fate::Later => {
                held(|held| ids.iter().for_each(|id| {
                    held.remove(id);
                }));
                Ok(())
            }
            Fate::Lost => lose(&self.space, &ids, cause).map(|()| state.emit("agent:watches", json!({ "fired": true }))),
        };
        if let Err(error) = result {
            log::error!("suivis d’une session fermée non mis à jour : {error}");
        }
    }
}

fn track(space: &Space, id: &str, conversation: &str, task: &AgentTask) -> AppResult<()> {
    held(|held| {
        held.insert(id.to_owned());
    });
    let command: Option<String> = task.detail.as_deref().map(|command| command.chars().take(MAX_COMMAND).collect());
    let payload = json!({ "instance": instance(), "commands": [{ "title": task.title, "command": command }] });
    let now = crate::kernel::clock::now_millis();
    open(space)?.execute(
        "INSERT INTO _alfred_agent_watches (id, conversation, event, filter, label, deadline, status, payload, created_at)
         VALUES (?1, ?2, ?3, 'null', ?4, ?5, 'running', ?6, ?7)",
        params![id, conversation, COMMAND, task.title, i64::MAX, payload.to_string(), now],
    )?;
    Ok(())
}

/// Commande finie, ou arrêtée par l’utilisateur : sa trace s’efface.
fn forget_traces(space: &Space, ids: &[String]) -> AppResult<()> {
    let db = open(space)?;
    for id in ids {
        db.execute("DELETE FROM _alfred_agent_watches WHERE id = ?1 AND status = 'running'", [id])?;
        held(|held| {
            held.remove(id);
        });
    }
    Ok(())
}

/// La commande est morte avec sa session : la trace se déclenche, raison « perdu », avec sa cause.
fn lose(space: &Space, ids: &[String], cause: &str) -> AppResult<()> {
    let db = open(space)?;
    for id in ids {
        db.execute(
            "UPDATE _alfred_agent_watches SET status = 'fired', reason = 'lost', fired_at = ?3,
               payload = json_set(payload, '$.commands[0].cause', ?2)
             WHERE id = ?1 AND status = 'running'",
            params![id, cause, crate::kernel::clock::now_millis()],
        )?;
        held(|held| {
            held.remove(id);
        });
    }
    Ok(())
}

/// Traces d’une exécution d’avant, ou d’un espace quitté : plus aucune session ne porte leur commande.
fn sweep(space: &Space) -> AppResult<()> {
    let ids: Vec<String> = {
        let db = open(space)?;
        let mut statement = db.prepare("SELECT id FROM _alfred_agent_watches WHERE status = 'running'")?;
        let ids: Vec<String> = statement.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?;
        ids
    };
    let orphans: Vec<String> = match HELD.lock() {
        Ok(held) => ids.into_iter().filter(|id| !held.contains(id)).collect(),
        Err(_) => Vec::new(),
    };
    lose(space, &orphans, "restarted")
}

/// Ce qui attend d’être livré. Les commandes perdues d’une même conversation font un seul message : elles sont réunies
/// dans le premier suivi.
pub fn pending(state: &AppState) -> AppResult<Vec<Value>> {
    let space = state.space()?;
    sweep(&space)?;
    let db = open(&space)?;
    let mut pending: Vec<Value> = Vec::new();
    for mut watch in list(state, None)?.into_iter().filter(|watch| watch["status"] == "fired") {
        if watch["reason"] != "lost" {
            watch["message"] = Value::String(wake_message(&watch));
            pending.push(watch);
            continue;
        }
        let commands = watch["payload"]["commands"].as_array().cloned().unwrap_or_default();
        let first = pending.iter_mut().find(|known| known["reason"] == "lost" && known["conversation"] == watch["conversation"]);
        let Some(first) = first else {
            watch["commands"] = Value::Array(commands);
            pending.push(watch);
            continue;
        };
        if let Some(known) = first["commands"].as_array_mut() {
            known.extend(commands);
        }
        first["payload"]["commands"] = first["commands"].clone();
        db.execute(
            "UPDATE _alfred_agent_watches SET payload = ?2 WHERE id = ?1",
            params![first["id"].as_str(), first["payload"].to_string()],
        )?;
        db.execute("DELETE FROM _alfred_agent_watches WHERE id = ?1", [watch["id"].as_str()])?;
    }
    Ok(pending)
}

/// Arrête tous les suivis d’une conversation (archivée, supprimée).
pub fn cancel_conversation(state: &AppState, conversation: &str) -> AppResult<()> {
    let db = open(&state.space()?)?;
    db.execute(
        "UPDATE _alfred_agent_watches SET status = 'cancelled' WHERE conversation = ?1 AND status IN ('running', 'waiting', 'fired')",
        [conversation],
    )?;
    state.emit("agent:watches", json!({ "conversation": conversation }));
    Ok(())
}

/// Le message déposé dans la conversation a été envoyé : le suivi ne relancera plus.
pub fn delivered(state: &AppState, id: &str) -> AppResult<()> {
    let db = open(&state.space()?)?;
    db.execute("UPDATE _alfred_agent_watches SET status = 'delivered' WHERE id = ?1 AND status = 'fired'", [id])?;
    Ok(())
}

fn fire(db: &Connection, id: &str, reason: &str, payload: Option<&Value>) -> AppResult<bool> {
    Ok(db.execute(
        "UPDATE _alfred_agent_watches SET status = 'fired', reason = ?2, payload = ?3, fired_at = ?4 WHERE id = ?1 AND status = 'waiting'",
        params![id, reason, payload.map(Value::to_string), crate::kernel::clock::now_millis()],
    )? > 0)
}

fn running() -> &'static std::sync::OnceLock<Arc<AppState>> {
    static STATE: std::sync::OnceLock<Arc<AppState>> = std::sync::OnceLock::new();
    &STATE
}

/// Appelé à chaque publication d’un événement de module (`module_events::publish`) : les suivis qui l’attendent
/// sont déclenchés, et l’interface prévenue.
pub fn published(space: &Space, event: &str, payload: &Value) {
    let result = match running().get() {
        Some(state) => on_event(state, space, event, payload),
        None => on_event_quietly(space, event, payload),
    };
    if let Err(error) = result {
        log::warn!("suivis d’agent sur {event} : {error}");
    }
}

fn on_event_quietly(space: &Space, event: &str, payload: &Value) -> AppResult<usize> {
    fire_matching(&open(space)?, event, payload)
}

fn fire_matching(db: &Connection, event: &str, payload: &Value) -> AppResult<usize> {
    let mut statement =
        db.prepare("SELECT id, filter FROM _alfred_agent_watches WHERE status = 'waiting' AND event = ?1 AND deadline > ?2")?;
    let candidates: Vec<(String, String)> = statement
        .query_map(params![event, crate::kernel::clock::now_millis()], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let mut fired = 0;
    for (id, filter) in candidates {
        if matches(&serde_json::from_str(&filter).unwrap_or(Value::Null), payload) && fire(db, &id, "event", Some(payload))? {
            fired += 1;
        }
    }
    Ok(fired)
}

/// Un événement de module vient d’être publié : les suivis qui l’attendent sont déclenchés.
pub fn on_event(state: &AppState, space: &Space, event: &str, payload: &Value) -> AppResult<usize> {
    let fired = fire_matching(&open(space)?, event, payload)?;
    if fired > 0 {
        state.emit("agent:watches", json!({ "fired": true }));
    }
    Ok(fired)
}

/// Échéances passées : les suivis expirés sont déclenchés, l’agent apprend que rien n’est arrivé.
pub fn expire(state: &AppState) -> AppResult<usize> {
    let Some(space) = state.try_space() else { return Ok(0) };
    let db = open(&space)?;
    let mut statement = db.prepare("SELECT id FROM _alfred_agent_watches WHERE status = 'waiting' AND deadline <= ?1")?;
    let expired: Vec<String> = statement.query_map([crate::kernel::clock::now_millis()], |row| row.get(0))?.collect::<Result<_, _>>()?;
    let mut fired = 0;
    for id in expired {
        if fire(&db, &id, "timeout", None)? {
            fired += 1;
        }
    }
    if fired > 0 {
        state.emit("agent:watches", json!({ "fired": true }));
    }
    Ok(fired)
}

/// Surveille les échéances tant qu’Alfred tourne.
pub fn start(state: Arc<AppState>) {
    let _ = running().set(state.clone());
    tauri::async_runtime::spawn(crate::kernel::blocking::off_workers(async move {
        loop {
            if let Err(error) = expire(&state) {
                log::warn!("échéances des suivis d’agent : {error}");
            }
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
    }));
}

/// Message déposé dans la conversation à la relance.
pub fn wake_message(watch: &Value) -> String {
    let label = watch["label"].as_str().unwrap_or_default();
    let event = watch["event"].as_str().unwrap_or_default();
    if watch["reason"] == "timeout" {
        return format!(
            "Relance automatique (suivi « {label} ») : l’événement {event} n’est pas arrivé avant l’échéance. Fais le point et décide de la suite."
        );
    }
    let payload = serde_json::to_string_pretty(&watch["payload"]).unwrap_or_default();
    format!("Relance automatique (suivi « {label} ») : l’événement {event} est arrivé.\n\n```json\n{payload}\n```\n\nReprends ton travail à partir de ce résultat.")
}

/// Une page (ou une fonction) n’agit que sur les conversations lancées par son module.
pub fn ensure_owned(state: &AppState, args: &Value, conversation: &str) -> AppResult<()> {
    let subject: crate::accounts::api::Subject = arg(args, "subject")?;
    let scope = state
        .app_db
        .lock()
        .ok()
        .and_then(|db| crate::kernel::app_db::agent_scope(&db, conversation).ok().flatten());
    match scope {
        // Conversation d’une page : l’utilisateur seul y parle ; le code du module n’y écrit ni ne la relance.
        Some(scope) if scope.only => Err(AppError::new("Cette conversation appartient à l’utilisateur : le code d’une page n’y écrit pas.")),
        Some(scope) if scope.module == subject.module => Ok(()),
        _ => Err(AppError::new("Cette conversation n’a pas été lancée par ce module.")),
    }
}

/// Commandes de l’interface : la coquille relance les conversations ; une page passe par `frame.agents.*`.
pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    Some(match command {
        "frame.agents.watch" => arg::<String>(args, "conversationId").and_then(|conversation| {
            ensure_owned(state, args, &conversation)?;
            create(state, &conversation, args)
        }),
        "frame.agents.cancelWatch" => arg::<String>(args, "id").and_then(|id| {
            let db = open(&state.space()?)?;
            let conversation: Option<String> = db
                .query_row("SELECT conversation FROM _alfred_agent_watches WHERE id = ?1", [&id], |row| row.get(0))
                .optional()?;
            let conversation = conversation.ok_or_else(|| AppError::new("Ce suivi n’existe pas."))?;
            ensure_owned(state, args, &conversation)?;
            cancel(state, &id, Some(&conversation)).map(|_| Value::Null)
        }),
        "frame.agents.owns" => arg::<String>(args, "conversationId")
            .and_then(|conversation| ensure_owned(state, args, &conversation))
            .map(|_| Value::Null),
        "agents.watches.list" => {
            opt_arg::<String>(args, "conversation").and_then(|conversation| list(state, conversation.as_deref()).map(Value::from))
        }
        "agents.watches.pending" => pending(state).map(Value::from),
        "agents.watches.delivered" => arg::<String>(args, "id").and_then(|id| delivered(state, &id)).map(|_| Value::Null),
        "agents.watches.cancel" => arg::<String>(args, "id").and_then(|id| cancel(state, &id, None)).map(|_| Value::Null),
        "agents.watches.cancelConversation" => {
            arg::<String>(args, "conversation").and_then(|conversation| cancel_conversation(state, &conversation)).map(|_| Value::Null)
        }
        "agents.watches.create" => arg::<String>(args, "conversation").and_then(|conversation| create(state, &conversation, args)),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> (Arc<AppState>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        state.set_space(Some(space));
        (state, dir)
    }

    #[test]
    fn a_watch_fires_once_on_its_event_and_survives_a_restart() {
        let (state, _dir) = state();
        let watch = create(&state, "conv", &json!({ "event": "ci/fin", "match": { "pipeline": 42 }, "label": "CI 42" })).unwrap();
        assert_eq!(watch["status"], "waiting");
        let space = state.space().unwrap();
        // Un autre pipeline ne la déclenche pas ; le bon, une seule fois.
        assert_eq!(on_event(&state, &space, "ci/fin", &json!({ "pipeline": 7 })).unwrap(), 0);
        assert_eq!(on_event(&state, &space, "ci/fin", &json!({ "pipeline": 42, "statut": "ok" })).unwrap(), 1);
        assert_eq!(on_event(&state, &space, "ci/fin", &json!({ "pipeline": 42 })).unwrap(), 0);
        // Rien n’est gardé en mémoire : une nouvelle lecture de la base retrouve le suivi déclenché.
        let pending = list(&state, None).unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0]["reason"], "event");
        let message = wake_message(&pending[0]);
        assert!(message.contains("CI 42") && message.contains("\"statut\": \"ok\""), "{message}");
        delivered(&state, watch["id"].as_str().unwrap()).unwrap();
        assert!(list(&state, Some("conv")).unwrap().is_empty());
    }

    #[test]
    fn deadlines_cancellation_and_validation() {
        let (state, _dir) = state();
        let watch = create(&state, "conv", &json!({ "event": "ci/fin", "timeoutMinutes": 1 })).unwrap();
        let db = open(&state.space().unwrap()).unwrap();
        db.execute("UPDATE _alfred_agent_watches SET deadline = 0", []).unwrap();
        assert_eq!(expire(&state).unwrap(), 1);
        let fired = list(&state, Some("conv")).unwrap();
        assert_eq!(fired[0]["reason"], "timeout");
        assert!(wake_message(&fired[0]).contains("n’est pas arrivé"));
        assert!(cancel(&state, watch["id"].as_str().unwrap(), None).is_err(), "déjà déclenché");

        let other = create(&state, "autre", &json!({ "event": "ci/fin" })).unwrap();
        assert!(cancel(&state, other["id"].as_str().unwrap(), Some("conv")).is_err(), "pas le sien");
        cancel_conversation(&state, "autre").unwrap();
        assert!(list(&state, Some("autre")).unwrap().is_empty());

        assert!(create(&state, "conv", &json!({ "event": "pas-de-module" })).is_err());
        assert!(create(&state, "conv", &json!({ "event": "ci/fin", "timeoutMinutes": 0 })).is_err());
        assert!(create(&state, "conv", &json!({ "event": "ci/fin", "match": [1] })).is_err());
        assert!(matches(&json!({ "a": 1 }), &json!({ "a": 1, "b": 2 })));
        assert!(!matches(&json!({ "a": 1 }), &json!({ "b": 2 })));
    }

    fn command(id: &str, title: &str, background: bool) -> AgentTask {
        let mut task = AgentTask::new(id, TaskKind::Command, title);
        task.background = background;
        task.detail = Some(format!("sh {title}"));
        task
    }

    /// Ce que la base garde des commandes de fond d’une conversation : (état, raison).
    fn traces(state: &AppState, conversation: &str) -> Vec<(String, Option<String>)> {
        let db = open(&state.space().unwrap()).unwrap();
        let mut statement = db
            .prepare("SELECT status, reason FROM _alfred_agent_watches WHERE conversation = ?1 ORDER BY created_at, id")
            .unwrap();
        let rows = statement.query_map([conversation], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
        rows.collect::<Result<_, _>>().unwrap()
    }

    fn follow(state: &AppState, conversation: &str) -> Follow {
        Follow::new(state.space().unwrap(), conversation.into())
    }

    #[test]
    fn a_background_command_leaves_a_trace_until_it_ends() {
        let (state, _dir) = state();
        let session = follow(&state, "conv");
        // Au premier plan, et un sous-agent : rien.
        session.task(&command("p", "ls", false));
        session.task(&AgentTask::new("a", TaskKind::Agent, "Relire"));
        assert!(traces(&state, "conv").is_empty());
        let mut waiting = command("b", "attendre", true);
        session.task(&waiting);
        session.task(&waiting);
        assert_eq!(traces(&state, "conv"), [("running".to_string(), None)]);
        // Invisible : ni « Relance à la fin de… », ni message.
        assert!(list(&state, Some("conv")).unwrap().is_empty());
        assert!(pending(&state).unwrap().is_empty());
        waiting.finish(super::super::event::TaskStatus::Failed, None);
        session.task(&waiting);
        assert!(traces(&state, "conv").is_empty());
    }

    #[test]
    fn a_closed_session_loses_its_commands_once_and_tells_them_together() {
        let (state, _dir) = state();
        let session = follow(&state, "conv");
        session.task(&command("b", "attendre", true));
        session.task(&command("s", "serveur", true));
        session.end(&state, Fate::Lost, "closed");
        // Ce que le harnais dit en mourant ne change plus rien.
        let mut late = command("b", "attendre", true);
        late.finish(super::super::event::TaskStatus::Stopped, None);
        session.task(&late);
        session.end(&state, Fate::Lost, "exited");
        let told = pending(&state).unwrap();
        assert_eq!(told.len(), 1, "{told:?}");
        assert_eq!(told[0]["reason"], "lost");
        assert!(told[0]["id"].as_str().unwrap().starts_with(LOST_PREFIX));
        let commands = told[0]["commands"].as_array().unwrap();
        assert_eq!(commands.len(), 2);
        assert!(commands.iter().all(|command| command["cause"] == "closed"), "{commands:?}");
        assert!(commands.iter().any(|command| command["command"] == "sh serveur"));
        // Pas livré : il reste à livrer, avec les deux commandes.
        assert_eq!(pending(&state).unwrap()[0]["commands"].as_array().unwrap().len(), 2);
        delivered(&state, told[0]["id"].as_str().unwrap()).unwrap();
        assert!(pending(&state).unwrap().is_empty());
    }

    #[test]
    fn stop_and_archive_relaunch_nothing_and_a_closing_alfred_relaunches_at_the_next_start() {
        let (state, _dir) = state();
        let stopped = follow(&state, "arret");
        stopped.task(&command("b", "attendre", true));
        stopped.end(&state, Fate::Drop, "closed");
        assert!(traces(&state, "arret").is_empty());

        let archived = follow(&state, "archive");
        archived.task(&command("b", "attendre", true));
        cancel_conversation(&state, "archive").unwrap();
        archived.end(&state, Fate::Lost, "closed");
        assert!(pending(&state).unwrap().is_empty());

        // Fermé normalement : la trace attend. Tué (`kill -9`) : elle reste « en cours » sans session qui la porte.
        let closing = follow(&state, "ferme");
        closing.task(&command("b", "attendre", true));
        closing.end(&state, Fate::Later, "closed");
        let killed = follow(&state, "tue");
        killed.task(&command("b", "attendre", true));
        let id = killed.traces.lock().unwrap().running["b"].clone();
        held(|held| {
            held.remove(&id);
        });
        let told = pending(&state).unwrap();
        assert_eq!(told.len(), 2, "{told:?}");
        assert!(told.iter().all(|watch| watch["commands"][0]["cause"] == "restarted"));
        // Un second démarrage ne relance pas deux fois.
        for watch in &told {
            delivered(&state, watch["id"].as_str().unwrap()).unwrap();
        }
        assert!(pending(&state).unwrap().is_empty());
    }

    #[test]
    fn a_session_keeps_its_commands_in_the_space_it_was_opened_in() {
        let (state, dir) = state();
        let first = state.space().unwrap();
        let session = follow(&state, "conv");
        session.task(&command("b", "attendre", true));
        state.set_space(Some(Space::open_or_create(&dir.path().join("autre"), Some("Autre")).unwrap()));
        session.end(&state, Fate::Later, "closed");
        assert!(pending(&state).unwrap().is_empty());
        state.set_space(Some(first));
        assert_eq!(pending(&state).unwrap().len(), 1);
    }

    #[test]
    fn a_base_that_cannot_be_read_is_an_error() {
        let (state, _dir) = state();
        state.set_space(None);
        assert!(pending(&state).is_err());
    }
}
