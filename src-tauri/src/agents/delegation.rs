//! Délégation entre agents (S11) : une conversation **coordinatrice** répartit son travail entre d’autres agents.
//!
//! - Une conversation ouverte par l’utilisateur devient coordinatrice à son premier `delegate` (`ensure_coordinator`) ;
//!   l’utilisateur peut aussi la marquer, et une page la lance avec `coordinator: true`. Elle reçoit les outils
//!   `delegate`, `task_status`, `read_report`, `relaunch_task`, `add_to_task`, `stop_task` et `archive_task`. Un
//!   délégué les a aussi : il délègue comme elle. Chacun n’agit que sur ses propres tâches.
//! - `delegate` reçoit une ou plusieurs tâches (objectif, dossier, mode, dépendances acycliques, harnais, modèle et effort).
//!   Le lot est validé en entier avant tout lancement ; un `requestId` déjà vu rend la même réponse.
//! - Un délégué reprend le harnais, le modèle et l’effort de la coordinatrice, sauf ce que sa tâche précise
//!   (`resolved`). Ce sont ceux de la session de la coordinatrice ; Alfred les garde à chacun de ses appels, pour les
//!   tâches qui partent après sa session.
//! - Chaque délégué finit par un contrat de retour (`status`, `summary`, `artifacts`, `questions`) ; son rapport
//!   complet est gardé et lu par pages. Une tâche ne part qu’une fois ses dépendances réussies ; un échec annule
//!   celles qui en dépendent.
//! - Les tâches sont gardées dans la base de l’espace : la coquille lance les conversations des tâches prêtes
//!   (`agents.tasks.claim`), puis rend leur contrat (`agents.tasks.report`) et relance la coordinatrice.
//! - Les tâches d’une coordinatrice partent dans l’interface qui tient sa session (ou celle d’un de ses délégués) :
//!   une autre interface ouverte sur le même Alfred (fenêtre cachée, navigateur par le pont de développement) les
//!   laisse. Sans cela, les délégués naissaient dans une interface que l’utilisateur ne regarde pas.
//! - Une tâche dont la session se ferme avant son rapport (rechargement de l’interface, CLI arrêté, Alfred quitté)
//!   passe « interrompue », avec la raison. L’interface la reprend dans la conversation du délégué, qui garde sa
//!   session de CLI ; après `MAX_RESUMES` reprises, elle passe en échec et la coordinatrice reçoit le rapport.
//! - La coordinatrice pilote chaque délégué. Elle le relance (`relaunch_task`) dans sa conversation, qui garde son
//!   contexte, ou dans une conversation neuve (`fresh`). Elle complète sa tâche (`add_to_task`) : la précision
//!   rejoint l’objectif et, s’il travaille, sa conversation. Elle l’arrête (`stop_task`) ou archive sa conversation
//!   (`archive_task`). Rust ne tient pas les conversations : l’outil inscrit l’action dans la tâche (`actions`), et
//!   `claim` la rend à l’interface qui tient le délégué, qui l’exécute. L’action survit ainsi à un rechargement.
//! - Le rapport d’une tâche qui ne travaille plus est ignoré : un délégué arrêté par la coordinatrice (ou avec elle)
//!   rend son tour annulé sans la relancer ; le résultat de l’outil lui suffit.
//! - Périmètre (AP-22 à AP-26, `docs/agents-et-pastille.md`) : le délégué d’un agent à fiche est cet agent, rattaché
//!   par le cœur (`attach`) : skills, dossiers, capacités, permissions et carnet de sa fiche, harnais et modèle de sa
//!   coordinatrice, et son autonomie (AP-68). Toute conversation, sauf une page, confie une tâche à un autre agent (`agent`), sur le
//!   harnais, le modèle et le module de son choix : Alfred ne refuse rien à un agent (AP-101). Personne ne relance un
//!   délégué ni un passage d’automatisation : il attend ses tâches dans son tour (`task_status` avec `wait`), et elles
//!   s’arrêtent avec lui (`passage_ended`, `report`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use rusqlite::Connection;
#[cfg(test)]
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::adapters::delegation_store as store;
use super::session::Harness;
use store::{actions_of, is_delegate, open, remember_harness, set_actions, tasks_of};
use crate::kernel::app_db::{self, AgentScope};
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
#[cfg(test)]
use crate::kernel::space::Space;
use crate::kernel::state::AppState;

#[path = "delegation_coordinators.rs"]
mod coordinators;
#[path = "delegation_batch.rs"]
mod batch;
#[path = "delegation_sessions.rs"]
mod sessions;
#[path = "delegation_reports.rs"]
mod reports;
#[path = "delegation_pilot.rs"]
mod pilot;

pub use coordinators::*;
pub use batch::*;
pub use sessions::*;
pub(in crate::agents) use sessions::Action;
pub use reports::*;
pub use pilot::*;

const SUMMARY_CHARS: usize = 600;
const REPORT_PAGE: usize = 4000;
/// Réponse d’un délégué jointe à son rapport (AP-54) : dix mails y tiennent ; au-delà, `read_report`.
const ANSWER_CHARS: usize = 8000;
const STATUSES: &[&str] = &["success", "partial", "failed", "needs_information", "cancelled"];
/// Reprises automatiques d’une tâche interrompue ; à l’interruption suivante, elle passe en échec.
const MAX_RESUMES: i64 = 2;
const CLOSED_REASON: &str =
    "Interrompue : la session du délégué s’est fermée avant son rapport (interface rechargée ou CLI arrêté).";
const STOPPED_REASON: &str = "Interrompue : Alfred s’est arrêté pendant la tâche.";
const STOPPED_BY_COORDINATOR: &str = "Arrêtée par la coordinatrice.";
/// Statuts d’une tâche qui travaille ou va travailler.
const WORKING: &[&str] = &["waiting", "ready", "running", "interrupted"];
/// Attente la plus longue d’un appel `task_status` avec `wait`, en secondes : sous le délai d’une commande des
/// harnais (deux minutes pour Claude Code), l’agent la répète.
const MAX_WAIT_SECONDS: u64 = 90;
const ENDED_WITH_PASSAGE: &str = "Arrêtée à la fin du passage de l’automatisation.";
const ENDED_WITH_DELEGATE: &str = "Arrêtée à la fin de la tâche du délégué qui l’a confiée.";
/// Début de `passage` pour les tâches qu’un délégué confie : elles vivent le temps de sa propre tâche.
const BY_DELEGATE: &str = "tache:";

/// Délégués d’une coordinatrice et coordinatrice d’un délégué, pour la liste des conversations.
pub fn links(state: &AppState) -> AppResult<Value> {
    let db = open(&state.space()?)?;
    let rows = store::delegate_links(&db)?;
    let coordinators = store::coordinators(&db)?;
    Ok(json!({ "delegates": rows, "coordinators": coordinators }))
}

/// Outils de délégation. Le suivi des tâches (tout sauf `delegate`) forme le
/// groupe `taches` : une seule ligne dans l’aide courte de la CLI, le détail par `alfred help <commande>`.
pub fn tools() -> Vec<Value> {
    let tool = |name: &str, description: &str, properties: Value, required: &[&str]| {
        let mut tool = json!({ "name": name, "description": description,
                "inputSchema": { "type": "object", "properties": properties, "required": required } });
        if name != "delegate" {
            tool["group"] = json!("taches");
        }
        tool
    };
    vec![
        tool(
            "delegate",
            "Confie une ou plusieurs tâches à d’autres agents. Chaque tâche : `key` unique, `goal` (objectif complet : le délégué ne voit pas cette conversation ; n’y nomme un skill que si l’utilisateur a demandé explicitement de faire la tâche avec ce skill, sans recopier son contenu ni son chemin), `path` (sous-dossier de ton dossier, ou chemin absolu en « Ne jamais demander ») ou `folder` ({ id, path } d’un dossier accordé au module), `mode` (« espace-de-travail » par défaut, ou « complet »), `dependsOn` (clés du lot), `provider`, `model` et `effort` facultatifs (par défaut : ceux de ta conversation), `module` (travail sur un module secret, ou à faire avec le modèle propre d’un module : le délégué prend le harnais, le modèle et l’effort du module et n’atteint que ce module ; une erreur `module-model` te le demande). Le lot est validé en entier ; une tâche part quand ses dépendances ont réussi. `requestId` rend la même réponse si tu répètes la demande. Termine ton tour ensuite : tu seras relancé avec chaque rapport. À utiliser pour plusieurs parties indépendantes (plusieurs modules), ou pour le travail d’un module secret ; sinon, pas pour une seule tâche ni un petit travail. Pour une seule mission à un autre agent, `send_to_agent` suffit. Un délégué ou un passage d’automatisation attend ses tâches dans son tour (`task_status --wait`).",
            json!({
                "requestId": { "type": "string" },
                "tasks": { "type": "array", "minItems": 1, "items": { "type": "object",
                    "properties": {
                        "key": { "type": "string" }, "goal": { "type": "string" }, "path": { "type": "string" },
                        "folder": { "type": "object" }, "mode": { "enum": ["espace-de-travail", "complet"] },
                        "dependsOn": { "type": "array", "items": { "type": "string" } },
                        "provider": { "enum": crate::agents::PROVIDERS }, "model": { "type": "string" },
                        "effort": { "type": "string" }, "module": { "type": "string" },
                        "agent": { "type": "string", "description": "Agent d’Alfred qui mène la tâche (`alfred agents`)." }
                    }, "required": ["key", "goal"] } },
            }),
            &["tasks"],
        ),
        tool(
            "task_status",
            "État des tâches que tu as déléguées : statut, résumé, livrables, questions. `wait` (secondes, 90 au plus) attend d’abord que toutes aient fini : dans une tâche déléguée ou un passage d’automatisation, personne ne te relance, répète-le jusqu’à leur fin.",
            json!({ "wait": { "type": "integer", "minimum": 1, "maximum": MAX_WAIT_SECONDS } }),
            &[],
        ),
        tool(
            "read_report",
            "Rapport complet d’une tâche déléguée, par pages de 4 000 caractères.",
            json!({ "id": { "type": "string" }, "page": { "type": "integer", "minimum": 0 } }),
            &["id"],
        ),
        tool(
            "relaunch_task",
            "Relance un délégué qui ne travaille plus (tâche finie, même réussie, arrêtée ou interrompue), avec une consigne facultative ajoutée à son objectif. Par défaut, il reprend dans sa conversation et garde son contexte ; `fresh: true` le relance dans une conversation neuve, avec l’objectif complet (obligatoire si sa conversation est archivée). Termine ton tour ensuite.",
            json!({ "id": { "type": "string" }, "instruction": { "type": "string" }, "fresh": { "type": "boolean" } }),
            &["id"],
        ),
        tool(
            "add_to_task",
            "Complète la tâche d’un délégué qui travaille ou n’est pas encore parti : la précision rejoint son objectif et, s’il travaille, sa conversation. Sa tâche reste en cours et rend un seul rapport. `question: true` en fait une question : le délégué y répond dans son rapport ; ne la repose pas. Pour une tâche finie, utilise `relaunch_task` avec `instruction`.",
            json!({ "id": { "type": "string" }, "instruction": { "type": "string" }, "question": { "type": "boolean" } }),
            &["id", "instruction"],
        ),
        tool(
            "stop_task",
            "Arrête un délégué qui travaille, ou une tâche pas encore partie : elle passe « cancelled », celles qui en dépendent sont annulées, et aucun rapport ne suit. `relaunch_task` la relance.",
            json!({ "id": { "type": "string" } }),
            &["id"],
        ),
        tool(
            "archive_task",
            "Archive la conversation d’un délégué, après l’avoir arrêté s’il travaillait. La tâche reste dans `task_status` (`archived`) ; seule une relance avec `fresh: true` la refait partir.",
            json!({ "id": { "type": "string" } }),
            &["id"],
        ),
    ]
}

/// Comme `call`, avec l’attente de `task_status` (`wait`, en secondes, `MAX_WAIT_SECONDS` au plus) : la réponse part
/// quand plus aucune tâche ne travaille, ou au bout de l’attente. Un passage d’automatisation attend ainsi ses
/// délégués dans son tour (AP-25).
pub async fn call_waiting(state: &AppState, conversation: &str, name: &str, args: &Value) -> Option<AppResult<Value>> {
    let wait = if name == "task_status" { args.get("wait").and_then(Value::as_u64).filter(|seconds| *seconds > 0) } else { None };
    // `is_coordinator` ouvre la base de l’espace : jamais pour un outil qui n’attend rien. Chaque outil de chaque agent
    // passe ici. Mesuré sous Windows : 65 ms de retard au repos, une demi-seconde en charge.
    if let Some(seconds) = wait.filter(|_| is_coordinator(state, conversation)) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(seconds.min(MAX_WAIT_SECONDS));
        let step = std::time::Duration::from_millis(if cfg!(test) { 20 } else { 1000 });
        while working_count(state, conversation) > 0 && std::time::Instant::now() < deadline {
            tokio::time::sleep(step).await;
        }
    }
    call(state, conversation, name, args)
}

/// Tâches de la coordinatrice qui travaillent ou vont travailler.
fn working_count(state: &AppState, coordinator: &str) -> i64 {
    let Some(db) = state.try_space().and_then(|space| open(&space).ok()) else { return 0 };
    store::working_count(&db, coordinator, WORKING).unwrap_or(0)
}

/// Appel d’un outil de délégation par la coordinatrice `conversation`.
pub fn call(state: &AppState, conversation: &str, name: &str, args: &Value) -> Option<AppResult<Value>> {
    if !matches!(
        name,
        "delegate" | "task_status" | "read_report" | "relaunch_task" | "add_to_task" | "stop_task" | "archive_task"
    ) {
        return None;
    }
    if name == "delegate" {
        if let Err(error) = ensure_coordinator(state, conversation) {
            return Some(Err(error));
        }
    } else if !is_coordinator(state, conversation) {
        return Some(Err(AppError::new("Cette conversation n’a encore rien délégué.")));
    }
    // La coordinatrice est en plein tour : Alfred garde son harnais pour les tâches qui partiront après sa session.
    if let Some(live) = super::session::harness_of(state, conversation) {
        if let Ok(db) = state.space().and_then(|space| open(&space)) {
            let _ = remember_harness(&db, conversation, &live);
        }
    }
    let result = match name {
        "delegate" => delegate(state, conversation, args),
        "task_status" => status_of_tasks(state, conversation).map(Value::from),
        "read_report" => arg::<String>(args, "id").and_then(|id| {
            let page = opt_arg::<usize>(args, "page")?.unwrap_or(0);
            read_report(state, conversation, &id, page)
        }),
        "relaunch_task" => arg::<String>(args, "id").and_then(|id| {
            let extra: Option<String> = opt_arg(args, "instruction")?;
            let fresh = opt_arg::<bool>(args, "fresh")?.unwrap_or(false);
            relaunch(state, conversation, &id, extra.as_deref(), fresh)
        }),
        "add_to_task" => arg::<String>(args, "id").and_then(|id| {
            let asked = opt_arg::<bool>(args, "question")?.unwrap_or(false);
            add_to_task(state, conversation, &id, &arg::<String>(args, "instruction")?, asked)
        }),
        "stop_task" => arg::<String>(args, "id").and_then(|id| stop_task(state, conversation, &id)),
        _ => arg::<String>(args, "id").and_then(|id| archive_task(state, conversation, &id)),
    };
    if name != "task_status" && name != "read_report" {
        sync_pill(state);
    }
    Some(result)
}

/// Tâches au travail, par coordinatrice : (coordinatrice, finies, en tout), comptées depuis la plus ancienne tâche
/// encore au travail (le lot en cours, pas tout l’historique).
fn progress(state: &AppState) -> AppResult<Vec<(String, usize, usize)>> {
    store::progress(&open(&state.space()?)?, WORKING)
}

/// Les tâches déléguées en cours se voient dans la pastille (AP-10), d’après la base : une activité par coordinatrice.
fn sync_pill(state: &AppState) {
    match progress(state) {
        #[cfg(not(test))]
        Ok(working) => state.port::<dyn crate::kernel::contracts::user::Activity>().delegations(state, working),
        #[cfg(test)]
        Ok(working) => tests_pill::sync(state, working),
        Err(error) => log::warn!("Tâches déléguées non montrées dans la pastille : {}", error.message),
    }
}

/// Tests : chaque test a son état et son espace, mais la pastille est commune. Un test ne ferme pas l’activité des
/// tâches d’un autre test : les coordinatrices des autres espaces restent montrées, telles que leur test les a
/// laissées. Le verrou garde chaque mise à jour entière.
#[cfg(test)]
mod tests_pill {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    use crate::kernel::state::AppState;

    /// Par coordinatrice : l’espace de son test, puis ses tâches finies et en tout.
    type Shown = HashMap<String, (String, usize, usize)>;

    pub fn sync(state: &AppState, mut working: Vec<(String, usize, usize)>) {
        static SHOWN: OnceLock<Mutex<Shown>> = OnceLock::new();
        let mut shown = SHOWN.get_or_init(Default::default).lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let space = state.try_space().map(|space| space.root.to_string_lossy().to_string()).unwrap_or_default();
        shown.retain(|_, (root, _, _)| *root != space);
        for (coordinator, done, total) in &working {
            shown.insert(coordinator.clone(), (space.clone(), *done, *total));
        }
        for (coordinator, (root, done, total)) in shown.iter() {
            if *root != space {
                working.push((coordinator.clone(), *done, *total));
            }
        }
        state.port::<dyn crate::kernel::contracts::user::Activity>().delegations(state, working);
    }
}

/// Commandes de la coquille.
pub async fn handle(state: &std::sync::Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    let result = commands(state, command, args)?;
    if !matches!(command, "agents.tasks.links" | "agents.tasks.list") {
        sync_pill(state);
    }
    Some(result)
}

fn commands(state: &AppState, command: &str, args: &Value) -> Option<AppResult<Value>> {
    Some(match command {
        "agents.coordinator.set" => (|| {
            let conversation: String = arg(args, "conversation")?;
            let on: bool = arg(args, "on")?;
            let cwd: String = opt_arg(args, "cwd")?.unwrap_or_default();
            let max_mode: String = opt_arg(args, "maxMode")?.unwrap_or_else(|| "complet".into());
            set_coordinator(state, &conversation, on, &cwd, &max_mode).map(|_| Value::Null)
        })(),
        "agents.tasks.claim" => (|| {
            let owner: Option<String> = opt_arg(args, "owner")?;
            let busy: Vec<String> = opt_arg(args, "busy")?.unwrap_or_default();
            let listening: Vec<String> = opt_arg(args, "listening")?.unwrap_or_default();
            claim(state, owner.as_deref(), &busy, &listening).map(Value::from)
        })(),
        "agents.tasks.defer" => (|| {
            defer(state, &arg::<String>(args, "id")?, &arg::<String>(args, "text")?).map(|_| Value::Null)
        })(),
        "agents.tasks.attach" => (|| {
            let (id, conversation) = (arg::<String>(args, "id")?, arg::<String>(args, "conversation")?);
            if opt_arg::<bool>(args, "thread")?.unwrap_or(false) {
                let harness = Harness { provider: opt_arg(args, "provider")?, model: opt_arg(args, "model")?, effort: None };
                attach_thread(state, &id, &conversation, &harness)
            } else {
                attach(state, &id, &conversation)
            }
            .map(|_| Value::Null)
        })(),
        "agents.tasks.followUp" => arg::<String>(args, "id").and_then(|id| follow_up(state, &id, &arg::<String>(args, "text")?)),
        "agents.tasks.report" => (|| {
            let full: String = opt_arg(args, "text")?.unwrap_or_default();
            report(state, &arg::<String>(args, "id")?, &args["contract"], &full)
        })(),
        "agents.tasks.stop" => arg::<String>(args, "coordinator").and_then(|coordinator| stop(state, &coordinator)).and_then(|stopped| Ok(serde_json::to_value(stopped)?)),
        "agents.tasks.links" => links(state),
        "agents.tasks.list" => arg::<String>(args, "coordinator")
            .and_then(|coordinator| tasks_of(&open(&state.space()?)?, &coordinator))
            .map(Value::from),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn setup() -> (Arc<AppState>, tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        state.set_space(Some(space));
        let work = dir.path().join("travail");
        for sub in ["front", "back"] {
            std::fs::create_dir_all(work.join(sub)).unwrap();
        }
        (state, dir, work)
    }

    fn task(key: &str, path: &str, depends: &[&str]) -> Value {
        json!({ "key": key, "goal": format!("Faire {key}"), "path": path, "dependsOn": depends })
    }

    /// Un outil sans rapport avec les tâches ne touche pas à la base de l’espace : elle peut être lente, ou prise.
    #[tokio::test]
    async fn a_tool_that_waits_for_no_task_never_opens_the_space_database() {
        let (state, dir, _) = setup();
        let database = dir.path().join("espace").join(crate::kernel::space::LOCAL_DIR).join("data.sqlite");
        assert!(!database.exists());
        assert!(call_waiting(&state, "c1", "meeting_start", &json!({})).await.is_none());
        assert!(!database.exists(), "base ouverte pour rien");
        // Le suivi d’une tâche, lui, la lit.
        assert!(call_waiting(&state, "c1", "task_status", &json!({ "wait": 1 })).await.unwrap().is_err());
        assert!(database.exists());
    }

    fn harness(provider: Option<&str>, model: Option<&str>, effort: Option<&str>) -> Harness {
        let owned = |value: Option<&str>| value.map(str::to_owned);
        Harness { provider: owned(provider), model: owned(model), effort: owned(effort) }
    }

    /// Harnais, modèle et effort d’une tâche réclamée, et si modèle et effort viennent de la coordinatrice.
    fn launched(task: &Value) -> (Option<&str>, Option<&str>, Option<&str>, bool) {
        (task["provider"].as_str(), task["model"].as_str(), task["effort"].as_str(), task["inherited"] == true)
    }

    /// Un délégué reprend le harnais, le modèle et l’effort de la coordinatrice ; ce que sa tâche précise l’emporte.
    /// Le modèle ne passe pas à un autre harnais, ni l’effort à un autre modèle.
    #[test]
    fn the_answer_comes_whole_without_its_contract() {
        let mails: String = (1..=10).map(|n| format!("{n}. Paul : objet {n}\n")).collect();
        let full = format!("{mails}\n```json\n{{ \"status\": \"success\", \"summary\": \"10 mails lus\" }}\n```");
        assert_eq!(answer_of(&full), (mails.trim_end().to_string(), false));
        assert_eq!(answer_of(&format!("Fait.\n```alfred-report\n{{\"status\":\"success\"}}\n```")).0, "Fait.");
        // Un bloc qui n’est pas le contrat reste ; le contrat seul ne laisse rien.
        let sample = "Voici :\n```json\n{ \"a\": 1 }\n```";
        assert_eq!(answer_of(sample).0, sample);
        assert_eq!(answer_of("```json\n{\"status\":\"success\"}\n```").0, "");
        let (text, cut) = answer_of(&"é".repeat(ANSWER_CHARS + 1));
        assert!(cut && text.chars().count() == ANSWER_CHARS);
    }

    #[test]
    fn a_delegate_takes_from_its_coordinator_what_its_task_leaves_out() {
        let opus = harness(Some("claude"), Some("opus"), Some("high"));
        let cases = [
            // (tâche, harnais du délégué, modèle et effort repris tels quels)
            (Harness::default(), harness(Some("claude"), Some("opus"), Some("high")), true),
            (harness(None, None, Some("max")), harness(Some("claude"), Some("opus"), Some("max")), true),
            (harness(Some("claude"), Some("opus"), None), harness(Some("claude"), Some("opus"), Some("high")), true),
            (harness(None, Some("sonnet"), None), harness(Some("claude"), Some("sonnet"), None), false),
            (harness(None, Some("sonnet"), Some("low")), harness(Some("claude"), Some("sonnet"), Some("low")), false),
            (harness(Some("codex"), None, None), harness(Some("codex"), None, None), false),
            (harness(Some("codex"), None, Some("low")), harness(Some("codex"), None, Some("low")), false),
            (harness(Some("opencode"), Some("a/b"), Some("x")), harness(Some("opencode"), Some("a/b"), Some("x")), false),
        ];
        for (task, expected, inherited) in cases {
            assert_eq!(resolved(&task, Some(&opus)), (expected, inherited), "tâche {task:?}");
        }
        // Le modèle par défaut du CLI se reprend aussi, tel quel : pas celui des réglages.
        let default = harness(Some("codex"), None, Some("medium"));
        assert_eq!(resolved(&Harness::default(), Some(&default)), (default.clone(), true));
        // Harnais de la coordinatrice inconnu : la tâche telle quelle.
        let sonnet = harness(None, Some("sonnet"), None);
        assert_eq!(resolved(&sonnet, None), (sonnet.clone(), false));
        assert_eq!(resolved(&sonnet, Some(&Harness::default())), (sonnet, false));
    }

    /// Le harnais gardé pendant le tour de la coordinatrice part avec chaque tâche prête. Une tâche relancée prend
    /// celui que la coordinatrice a au moment de la relance ; ce que la tâche précise ne change pas.
    #[test]
    fn claimed_and_relaunched_tasks_carry_the_coordinator_harness() {
        let (state, _dir, work) = setup();
        // Coordinatrice marquée par l’utilisateur ou lancée par une page (`coordinator: true`).
        set_coordinator(&state, "coord", true, &work.to_string_lossy(), "espace-de-travail").unwrap();
        let db = open(&state.space().unwrap()).unwrap();
        remember_harness(&db, "coord", &harness(Some("claude"), Some("opus"), Some("high"))).unwrap();
        let batch = json!({ "tasks": [
            { "key": "notes", "goal": "Module notes" },
            { "key": "contacts", "goal": "Module contacts", "model": "sonnet" },
            { "key": "documents", "goal": "Base documentaire", "provider": "codex", "model": "gpt-5", "effort": "low" },
        ] });
        let delegated = delegate(&state, "coord", &batch).unwrap();
        assert_eq!(delegated["tasks"][2]["effort"], "low", "{delegated}");
        let bad = json!({ "tasks": [{ "key": "a", "goal": "x", "effort": "élevé; rm -rf /" }] });
        assert!(delegate(&state, "coord", &bad).is_err(), "un effort se vérifie comme un modèle");
        let ready = claim(&state, None, &[], &[]).unwrap();
        assert_eq!(
            ready.iter().map(launched).collect::<Vec<_>>(),
            [
                (Some("claude"), Some("opus"), Some("high"), true),
                (Some("claude"), Some("sonnet"), None, false),
                (Some("codex"), Some("gpt-5"), Some("low"), false),
            ]
        );
        for task in &ready {
            report(&state, task["id"].as_str().unwrap(), &json!({ "status": "failed", "summary": "Échec" }), "").unwrap();
        }
        // L’utilisateur passe la coordinatrice sur Sonnet · maximal, puis elle relance deux tâches.
        remember_harness(&db, "coord", &harness(Some("claude"), Some("sonnet"), Some("max"))).unwrap();
        relaunch(&state, "coord", ready[0]["id"].as_str().unwrap(), None, true).unwrap();
        relaunch(&state, "coord", ready[2]["id"].as_str().unwrap(), Some("Réessaie"), true).unwrap();
        assert_eq!(
            claim(&state, None, &[], &[]).unwrap().iter().map(launched).collect::<Vec<_>>(),
            [(Some("claude"), Some("sonnet"), Some("max"), true), (Some("codex"), Some("gpt-5"), Some("low"), false)]
        );
        // Marquer de nouveau la coordinatrice garde son harnais.
        set_coordinator(&state, "coord", true, &work.to_string_lossy(), "espace-de-travail").unwrap();
        assert_eq!(coordinator_harness(&state, &db, "coord"), Some(harness(Some("claude"), Some("sonnet"), Some("max"))));
    }

    /// Une base d’avant l’héritage du harnais reçoit ses colonnes ; ses tâches partent comme les autres.
    #[test]
    fn an_older_base_gets_the_harness_columns() {
        let (state, _dir, work) = setup();
        let space = state.space().unwrap();
        space.open_database()
            .unwrap()
            .execute_batch(
                "CREATE TABLE _alfred_agent_coordinators (
                   conversation TEXT PRIMARY KEY, cwd TEXT NOT NULL, max_mode TEXT NOT NULL, since INTEGER NOT NULL);
                 CREATE TABLE _alfred_agent_tasks (
                   id TEXT PRIMARY KEY, coordinator TEXT NOT NULL, request_id TEXT, key TEXT NOT NULL, goal TEXT NOT NULL,
                   cwd TEXT NOT NULL, mode TEXT NOT NULL, depends TEXT NOT NULL, provider TEXT, model TEXT,
                   status TEXT NOT NULL, conversation TEXT, summary TEXT, report TEXT, artifacts TEXT, questions TEXT,
                   position INTEGER NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);",
            )
            .unwrap();
        set_coordinator(&state, "coord", true, &work.to_string_lossy(), "espace-de-travail").unwrap();
        remember_harness(&open(&space).unwrap(), "coord", &harness(Some("claude"), Some("opus"), Some("high"))).unwrap();
        delegate(&state, "coord", &json!({ "tasks": [{ "key": "a", "goal": "x", "effort": "max" }] })).unwrap();
        assert_eq!(launched(&claim(&state, None, &[], &[]).unwrap()[0]), (Some("claude"), Some("opus"), Some("max"), true));
    }

    /// Une conversation ouverte par l’utilisateur délègue sans être marquée ; la réponse conseille un sous-agent natif
    /// (AP-87). Un délégué délègue aussi (AP-101) ; une conversation de page, non.
    #[test]
    fn a_user_conversation_and_its_delegates_delegate_but_a_page_does_not() {
        let (state, _dir, _work) = setup();
        assert!(may_delegate(&state, "utilisateur"));
        let two = json!({ "tasks": [{ "key": "notes", "goal": "Module notes" }, { "key": "contacts", "goal": "Module contacts" }] });
        let delegated = call(&state, "utilisateur", "delegate", &two).unwrap().unwrap();
        assert!(delegated["hint"].as_str().unwrap().contains("sous-agent de ton harnais"), "{delegated}");
        assert_eq!(delegated["tasks"].as_array().map(Vec::len), Some(2), "{delegated}");
        assert!(is_coordinator(&state, "utilisateur"));
        let ready = claim(&state, None, &[], &[]).unwrap();
        assert_eq!(ready.len(), 2, "deux modules indépendants partent ensemble");
        assert!(ready.iter().all(|task| task["autonomy"] == "ask"), "le mode de sa coordinatrice (AP-68)");
        // Le délégué délègue à son tour.
        attach(&state, ready[0]["id"].as_str().unwrap(), "delegue-notes").unwrap();
        assert!(may_delegate(&state, "delegue-notes"));
        call(&state, "delegue-notes", "delegate", &two).unwrap().unwrap();
        // Une conversation de page ne devient pas coordinatrice d’elle-même.
        let scope = AgentScope { module: "notes".into(), ..AgentScope::default() };
        crate::kernel::app_db::set_agent_scope(&state.app_db.lock().unwrap(), "page", &scope).unwrap();
        assert!(!may_delegate(&state, "page"));
        assert!(call(&state, "page", "delegate", &two).unwrap().is_err());
        // En « Autonomie totale », les délégués peuvent l’être aussi.
        crate::agents::consents::TEST_AUTONOMY.lock().unwrap().push(("totale", crate::agents::session::Autonomy::Auto));
        let full = json!({ "tasks": [{ "key": "a", "goal": "x", "mode": "complet" }] });
        set_coordinator(&state, "totale", true, &state.space().unwrap().root.to_string_lossy(), "complet").unwrap();
        assert!(call(&state, "totale", "delegate", &full).unwrap().is_ok());
        // Son harnais ne borne aucun dossier : ses tâches non plus.
        let elsewhere = tempfile::tempdir().unwrap();
        for path in [elsewhere.path().to_string_lossy().to_string(), "..".into()] {
            let task = json!({ "tasks": [{ "key": path, "goal": "x", "path": path }] });
            call(&state, "totale", "delegate", &task).unwrap().unwrap_or_else(|error| panic!("{path} : {}", error.message));
        }
        crate::agents::consents::TEST_AUTONOMY.lock().unwrap().retain(|(conversation, _)| *conversation != "totale");
    }

    /// AP-10 : les tâches au travail d’une coordinatrice se voient dans la pastille, avec leur avancement ; l’activité
    /// se ferme quand plus rien ne travaille.
    #[test]
    fn delegated_tasks_show_in_the_pill_while_they_work() {
        let (state, _dir, _work) = setup();
        let coordinator = format!("pastille-{}", uuid::Uuid::new_v4().simple());
        let two = json!({ "tasks": [{ "key": "notes", "goal": "Module notes" }, { "key": "contacts", "goal": "Module contacts" }] });
        set_coordinator(&state, &coordinator, true, &state.space().unwrap().root.to_string_lossy(), "espace-de-travail").unwrap();
        call(&state, &coordinator, "delegate", &two).unwrap().unwrap();
        assert_eq!(progress(&state).unwrap(), vec![(coordinator.clone(), 0, 2)]);
        let shown = |coordinator: &str| crate::pill::activities::test_find_delegation(coordinator);
        assert_eq!(shown(&coordinator).map(|(_, detail, progress)| (detail, progress)), Some((Some("0 sur 2 finies".into()), Some(0.0))));
        let ready = claim(&state, None, &[], &[]).unwrap();
        attach(&state, ready[0]["id"].as_str().unwrap(), "delegue-1").unwrap();
        report(&state, ready[0]["id"].as_str().unwrap(), &json!({ "status": "success", "summary": "Fait." }), "").unwrap();
        sync_pill(&state);
        assert_eq!(shown(&coordinator).and_then(|(_, detail, _)| detail).as_deref(), Some("1 sur 2 finies"));
        stop(&state, &coordinator).unwrap();
        sync_pill(&state);
        assert!(shown(&coordinator).is_none(), "plus rien ne travaille : l’activité se ferme");
    }

    #[test]
    fn three_dependent_tasks_on_two_folders() {
        let (state, _dir, work) = setup();
        let cwd = work.to_string_lossy().to_string();
        assert!(delegate(&state, "coord", &json!({ "tasks": [task("a", "front", &[])] })).is_err(), "pas coordinatrice");
        set_coordinator(&state, "coord", true, &cwd, "espace-de-travail").unwrap();

        // Tout le lot est refusé : boucle, dépendance absente, dossier hors de la coordinatrice en « espace-de-travail ».
        let cycle = json!({ "tasks": [task("a", "front", &["b"]), task("b", "back", &["a"])] });
        assert!(delegate(&state, "coord", &cycle).unwrap_err().message.contains("boucle"));
        assert!(delegate(&state, "coord", &json!({ "tasks": [task("a", "front", &["z"])] })).is_err());
        assert!(delegate(&state, "coord", &json!({ "tasks": [task("a", "../..", &[])] })).is_err());
        assert!(claim(&state, None, &[], &[]).unwrap().is_empty(), "un lot refusé ne lance rien");

        let batch = json!({ "requestId": "r1", "tasks": [
            task("api", "back", &[]), task("ecran", "front", &["api"]), task("doc", "front", &["api", "ecran"]),
        ] });
        delegate(&state, "coord", &batch).unwrap();
        assert_eq!(delegate(&state, "coord", &batch).unwrap()["repeated"], true, "même requestId, même réponse");
        let ready = claim(&state, None, &[], &[]).unwrap();
        assert_eq!(ready.len(), 1);
        assert_eq!(ready[0]["key"], "api");
        assert_eq!(ready[0]["autonomy"], "ask", "le mode de sa coordinatrice (AP-68)");
        assert!(ready[0]["cwd"].as_str().unwrap().ends_with("back"));
        attach(&state, ready[0]["id"].as_str().unwrap(), "delegue-api").unwrap();

        std::fs::write(work.join("back").join("api.md"), "ok").unwrap();
        let done = report(
            &state,
            ready[0]["id"].as_str().unwrap(),
            &json!({ "status": "success", "summary": "API prête", "artifacts": ["api.md", "absent.md", "../x"] }),
            "Rapport complet",
        )
        .unwrap();
        assert_eq!(done["coordinator"], "coord");
        assert!(done["message"].as_str().unwrap().contains("Livrables (dans") && !done["message"].as_str().unwrap().contains("absent.md"));
        // La réponse entière arrive avec le rapport, sans son bloc de contrat (AP-54).
        assert!(done["message"].as_str().unwrap().contains("<reponse>\nRapport complet\n</reponse>"));
        let next = claim(&state, None, &[], &[]).unwrap();
        assert_eq!(next.iter().map(|task| task["key"].as_str().unwrap()).collect::<Vec<_>>(), ["ecran"]);
        // L’écran échoue : la documentation, qui en dépend, est annulée.
        report(&state, next[0]["id"].as_str().unwrap(), &json!({ "status": "failed", "summary": "Échec" }), "").unwrap();
        let tasks = tasks_of(&open(&state.space().unwrap()).unwrap(), "coord").unwrap();
        assert_eq!(tasks.iter().map(|task| task["status"].as_str().unwrap()).collect::<Vec<_>>(), ["success", "failed", "cancelled"]);
        assert!(claim(&state, None, &[], &[]).unwrap().is_empty());

        // Relance de l’écran avec une précision ; la page du rapport se lit.
        relaunch(&state, "coord", next[0]["id"].as_str().unwrap(), Some("Utilise la v2"), true).unwrap();
        let again = claim(&state, None, &[], &[]).unwrap();
        assert!(again[0]["goal"].as_str().unwrap().ends_with("Utilise la v2"));
        assert_eq!(read_report(&state, "coord", ready[0]["id"].as_str().unwrap(), 0).unwrap()["text"], "Rapport complet");
        assert!(read_report(&state, "autre", ready[0]["id"].as_str().unwrap(), 0).is_err());
        // Arrêter la coordinatrice annule le reste et rend les délégués en cours.
        attach(&state, again[0]["id"].as_str().unwrap(), "delegue-ecran").unwrap();
        assert_eq!(stop(&state, "coord").unwrap().running, ["delegue-ecran"]);
    }

    fn status_of(state: &AppState, id: &str) -> (String, Option<String>) {
        open(&state.space().unwrap())
            .unwrap()
            .query_row("SELECT status, summary FROM _alfred_agent_tasks WHERE id = ?1", [id], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
    }

    /// Deux interfaces sur le même Alfred (fenêtre cachée et navigateur par le pont) : les tâches partent dans celle
    /// qui tient la session de la coordinatrice, puis dans celle qui tient un de ses délégués. Sans session vivante,
    /// la première venue les prend.
    #[test]
    fn tasks_go_to_the_interface_that_holds_the_coordinator() {
        let (state, _dir, work) = setup();
        set_coordinator(&state, "coord", true, &work.to_string_lossy(), "espace-de-travail").unwrap();
        delegate(&state, "coord", &json!({ "tasks": [task("api", "back", &[]), task("ecran", "front", &[])] })).unwrap();
        let browser = |conversation: &str| (conversation == "coord").then(|| "navigateur".to_string());
        assert!(claim_with(&state, Some("fenetre-cachee"), &[], &[], &browser).unwrap().is_empty());
        assert!(claim_with(&state, None, &[], &[], &browser).unwrap().is_empty(), "une interface sans nom non plus");
        let mine = claim_with(&state, Some("navigateur"), &[], &[], &browser).unwrap();
        assert_eq!(mine.iter().map(|task| task["launch"].as_str().unwrap()).collect::<Vec<_>>(), ["start", "start"]);

        // Session de la coordinatrice fermée : un délégué en cours suffit à garder ses tâches dans son interface.
        attach(&state, mine[0]["id"].as_str().unwrap(), "delegue-api").unwrap();
        report(&state, mine[1]["id"].as_str().unwrap(), &json!({ "status": "failed", "summary": "Échec" }), "").unwrap();
        relaunch(&state, "coord", mine[1]["id"].as_str().unwrap(), None, true).unwrap();
        let delegate_held = |conversation: &str| (conversation == "delegue-api").then(|| "navigateur".to_string());
        assert!(claim_with(&state, Some("fenetre-cachee"), &[], &[], &delegate_held).unwrap().is_empty());
        assert_eq!(claim_with(&state, Some("navigateur"), &[], &[], &delegate_held).unwrap().len(), 1);
    }

    /// La session d’un délégué se ferme avant son rapport : sa tâche passe « interrompue », avec la raison. Elle est
    /// reprise deux fois dans la conversation du délégué, puis rendue en échec à la coordinatrice, et se relance.
    #[test]
    fn a_closed_delegate_session_interrupts_its_task_which_resumes_then_fails() {
        let (state, _dir, work) = setup();
        set_coordinator(&state, "coord", true, &work.to_string_lossy(), "espace-de-travail").unwrap();
        delegate(&state, "coord", &json!({ "tasks": [task("api", "back", &[])] })).unwrap();
        let id = claim(&state, None, &[], &[]).unwrap()[0]["id"].as_str().unwrap().to_owned();
        attach(&state, &id, "delegue-api").unwrap();
        session_closed(&state, "autre-conversation");
        assert_eq!(status_of(&state, &id).0, "running", "une autre session ne touche pas la tâche");

        for round in 1..=MAX_RESUMES {
            session_closed(&state, "delegue-api");
            assert_eq!(status_of(&state, &id), ("interrupted".to_string(), Some(CLOSED_REASON.to_string())));
            assert!(claim(&state, None, std::slice::from_ref(&id), &[]).unwrap().is_empty(), "l’interface qui la fait avancer la garde");
            let resumed = claim(&state, None, &[], &[]).unwrap();
            assert_eq!(resumed.len(), 1, "reprise {round}");
            assert_eq!((resumed[0]["launch"].as_str(), resumed[0]["conversation"].as_str()), (Some("resume"), Some("delegue-api")));
            assert_eq!(status_of(&state, &id).0, "running");
        }
        // Session fermée par l’interface rechargée : la tâche reprend chez elle, pas dans une autre ouverte à côté.
        closing(&state, "delegue-api", "navigateur");
        session_closed(&state, "delegue-api");
        assert!(claim(&state, Some("fenetre-cachee"), &[], &[]).unwrap().is_empty());
        let given_up = claim(&state, Some("navigateur"), &[], &[]).unwrap();
        assert_eq!(given_up[0]["launch"], "report");
        assert!(given_up[0]["message"].as_str().unwrap().contains("Interrompue"), "{}", given_up[0]);
        assert_eq!(status_of(&state, &id).0, "failed");
        relaunch(&state, "coord", &id, None, true).unwrap();
        assert_eq!(claim(&state, None, &[], &[]).unwrap()[0]["launch"], "start", "relancée, elle repart de zéro");
    }

    /// Une tâche restée « en cours » d’une exécution arrêtée d’Alfred est interrompue, puis reprise ; la coordinatrice
    /// relance aussi une tâche interrompue.
    #[test]
    fn a_task_left_running_by_a_stopped_alfred_resumes() {
        let (state, _dir, work) = setup();
        set_coordinator(&state, "coord", true, &work.to_string_lossy(), "espace-de-travail").unwrap();
        delegate(&state, "coord", &json!({ "tasks": [task("api", "back", &[]), task("ecran", "front", &[])] })).unwrap();
        let db = open(&state.space().unwrap()).unwrap();
        db.execute("UPDATE _alfred_agent_tasks SET status = 'running', conversation = 'delegue-' || key", []).unwrap();
        let resumed = claim(&state, None, &[], &[]).unwrap();
        assert_eq!(resumed.iter().map(|task| task["launch"].as_str().unwrap()).collect::<Vec<_>>(), ["resume", "resume"]);
        let api = resumed[0]["id"].as_str().unwrap();
        assert!(claim(&state, None, &[], &[]).unwrap().is_empty(), "reprise, elle n’est plus interrompue");
        session_closed(&state, "delegue-api");
        relaunch(&state, "coord", api, Some("Reprends de zéro"), true).unwrap();
        assert_eq!(claim(&state, None, &[], &[]).unwrap()[0]["launch"], "start");
        // Arrêter la coordinatrice annule aussi une tâche interrompue.
        session_closed(&state, "delegue-ecran");
        stop(&state, "coord").unwrap();
        assert_eq!(status_of(&state, resumed[1]["id"].as_str().unwrap()).0, "cancelled");
    }

    /// Une fermeture demandée par l’interface d’une autre instance (un autre test, en parallèle) ne retient pas la
    /// tâche d’un délégué du même nom : c’était la cause de l’échec intermittent du test ci-dessus.
    #[test]
    fn a_closing_in_another_instance_does_not_hold_a_task() {
        let (other, _other_dir, _) = setup();
        closing(&other, "delegue-api", "navigateur");
        let (state, _dir, work) = setup();
        set_coordinator(&state, "coord", true, &work.to_string_lossy(), "espace-de-travail").unwrap();
        delegate(&state, "coord", &json!({ "tasks": [task("api", "back", &[])] })).unwrap();
        let db = open(&state.space().unwrap()).unwrap();
        db.execute("UPDATE _alfred_agent_tasks SET status = 'interrupted', conversation = 'delegue-' || key", []).unwrap();
        assert_eq!(claim(&state, None, &[], &[]).unwrap().len(), 1);
        assert!(other.delegate_closers.lock().unwrap().contains_key("delegue-api"), "l’autre instance garde la sienne");
    }

    /// Tâches parties avec leur délégué (`<préfixe>-<clé>`), en cours. Les fermetures de session (`closers`) sont
    /// propres à chaque `AppState` : deux tests parallèles peuvent nommer leurs délégués de la même façon.
    fn running_task(state: &AppState, work: &Path, prefix: &str, keys: &[(&str, &[&str])]) -> Vec<String> {
        set_coordinator(state, "coord", true, &work.to_string_lossy(), "espace-de-travail").unwrap();
        let tasks: Vec<Value> = keys.iter().map(|(key, depends)| task(key, "back", depends)).collect();
        delegate(state, "coord", &json!({ "tasks": tasks })).unwrap();
        let ids: Vec<String> = tasks_of(&open(&state.space().unwrap()).unwrap(), "coord")
            .unwrap()
            .iter()
            .map(|task| task["id"].as_str().unwrap().to_owned())
            .collect();
        for task in claim(state, None, &[], &[]).unwrap() {
            let id = task["id"].as_str().unwrap();
            attach(state, id, &format!("{prefix}-{}", task["key"].as_str().unwrap())).unwrap();
        }
        ids
    }

    fn archive_conversation(state: &AppState, conversation: &str) {
        state
            .app_db
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO conversations (id, space, updated_at, data) VALUES (?1, 'espace', '0', ?2)",
                params![conversation, json!({ "id": conversation, "archived": true }).to_string()],
            )
            .unwrap();
    }

    fn goal_of(state: &AppState, id: &str) -> String {
        open(&state.space().unwrap())
            .unwrap()
            .query_row("SELECT goal FROM _alfred_agent_tasks WHERE id = ?1", [id], |row| row.get(0))
            .unwrap()
    }

    /// Un délégué fini, même avec succès, se relance dans sa conversation : il garde son contexte et reçoit la
    /// consigne. `fresh` le relance dans une conversation neuve. Une tâche qui travaille ne se relance pas.
    #[test]
    fn a_delegate_is_relaunched_in_its_own_conversation() {
        let (state, _dir, work) = setup();
        let ids = running_task(&state, &work, "relance", &[("api", &[])]);
        let id = &ids[0];
        let refused = relaunch(&state, "coord", id, None, false).unwrap_err();
        assert!(refused.message.contains("add_to_task"), "{}", refused.message);
        report(&state, id, &json!({ "status": "success", "summary": "API prête" }), "").unwrap();

        let relaunched = relaunch(&state, "coord", id, Some("Ajoute les tests"), false).unwrap();
        assert_eq!(relaunched["conversation"], "same");
        let again = claim(&state, None, &[], &[]).unwrap();
        assert_eq!(again.len(), 1);
        assert_eq!(
            (again[0]["launch"].as_str(), again[0]["conversation"].as_str(), again[0]["message"].as_str()),
            (Some("continue"), Some("relance-api"), Some("Ajoute les tests"))
        );
        assert!(goal_of(&state, id).ends_with("Précision de la coordinatrice : Ajoute les tests"));
        assert_eq!(status_of(&state, id).0, "running");

        // Sans consigne, elle repart aussi dans sa conversation ; `fresh` repart de zéro.
        report(&state, id, &json!({ "status": "partial", "summary": "À moitié" }), "").unwrap();
        relaunch(&state, "coord", id, None, false).unwrap();
        let plain = claim(&state, None, &[], &[]).unwrap();
        assert_eq!((plain[0]["launch"].as_str(), plain[0]["message"].as_str()), (Some("continue"), None));
        report(&state, id, &json!({ "status": "failed", "summary": "Échec" }), "").unwrap();
        assert_eq!(relaunch(&state, "coord", id, None, true).unwrap()["conversation"], "new");
        let fresh = claim(&state, None, &[], &[]).unwrap();
        assert_eq!((fresh[0]["launch"].as_str(), fresh[0]["conversation"].as_str()), (Some("start"), None));
    }

    /// Une précision rejoint l’objectif. Délégué au travail : elle part dans sa conversation, chez l’interface qui
    /// attend son tour ; arrivée après son rapport, elle le relance dans sa conversation ; pendant une interruption,
    /// elle part avec la reprise. Une tâche pas encore partie la reçoit avec son objectif.
    #[test]
    fn a_coordinator_adds_to_a_delegate_task() {
        let (state, _dir, work) = setup();
        let ids = running_task(&state, &work, "ajout", &[("api", &[]), ("ecran", &["api"])]);
        let (api, ecran) = (&ids[0], &ids[1]);

        // Tâche en attente : l’objectif seul.
        assert_eq!(add_to_task(&state, "coord", ecran, "Mode sombre", false).unwrap()["delivered"], "goal");
        assert!(goal_of(&state, ecran).ends_with("Précision de la coordinatrice : Mode sombre"));
        assert!(actions_of(&open(&state.space().unwrap()).unwrap(), ecran).unwrap().is_empty());

        // Délégué au travail : la précision attend l’interface qui attend son tour.
        assert_eq!(add_to_task(&state, "coord", api, "Utilise la v2", false).unwrap()["delivered"], "conversation");
        assert!(goal_of(&state, api).ends_with("Précision de la coordinatrice : Utilise la v2"));
        assert!(claim(&state, None, std::slice::from_ref(api), &[]).unwrap().is_empty(), "personne n’attend son tour ici");
        let message = claim(&state, None, std::slice::from_ref(api), std::slice::from_ref(api)).unwrap();
        assert_eq!(
            (message[0]["launch"].as_str(), message[0]["conversation"].as_str(), message[0]["message"].as_str()),
            (Some("message"), Some("ajout-api"), Some("Précision de la coordinatrice : Utilise la v2"))
        );
        assert!(claim(&state, None, std::slice::from_ref(api), std::slice::from_ref(api)).unwrap().is_empty(), "livrée une seule fois");
        assert_eq!(status_of(&state, api).0, "running", "la tâche reste en cours");

        // Livrée trop tard (le tour venait de finir) : rendue à la tâche, elle relance le délégué dans sa conversation.
        defer(&state, api, "Précision de la coordinatrice : Ajoute un index").unwrap();
        report(&state, api, &json!({ "status": "success", "summary": "API prête" }), "").unwrap();
        let late = claim(&state, None, &[], &[]).unwrap();
        let continued = late.iter().find(|task| task["id"] == api.as_str()).unwrap();
        assert_eq!(
            (continued["launch"].as_str(), continued["message"].as_str()),
            (Some("continue"), Some("Précision de la coordinatrice : Ajoute un index"))
        );

        // Pendant une interruption : la précision part avec la reprise.
        session_closed(&state, "ajout-api");
        add_to_task(&state, "coord", api, "Garde les noms", false).unwrap();
        let resumed = claim(&state, None, &[], &[]).unwrap();
        let resumed = resumed.iter().find(|task| task["id"] == api.as_str()).unwrap();
        assert_eq!(
            (resumed["launch"].as_str(), resumed["message"].as_str()),
            (Some("resume"), Some("Précision de la coordinatrice : Garde les noms"))
        );

        // Tâche finie : la relance avec consigne.
        report(&state, api, &json!({ "status": "success", "summary": "API prête" }), "").unwrap();
        let refused = add_to_task(&state, "coord", api, "Encore", false).unwrap_err();
        assert!(refused.message.contains("relaunch_task"), "{}", refused.message);
        assert!(add_to_task(&state, "coord", ecran, " ", false).is_err(), "une précision vide est refusée");
    }

    /// Une question de la coordinatrice part dans la conversation du délégué avec la consigne d’y répondre dans son
    /// rapport. Elle ne change pas l’objectif d’un délégué au travail.
    #[test]
    fn a_coordinator_asks_a_delegate_a_question() {
        let (state, _dir, work) = setup();
        let ids = running_task(&state, &work, "question", &[("api", &[])]);
        let api = &ids[0];
        let goal = goal_of(&state, api);
        assert_eq!(add_to_task(&state, "coord", api, "Quelle version ?", true).unwrap()["delivered"], "conversation");
        assert_eq!(goal_of(&state, api), goal, "l’objectif ne change pas");
        let message = claim(&state, None, std::slice::from_ref(api), std::slice::from_ref(api)).unwrap();
        let text = message[0]["message"].as_str().unwrap();
        assert!(text.starts_with("Question de la coordinatrice : Quelle version ?"), "{text}");
        assert!(text.contains("Réponds-y"), "{text}");
    }

    /// Arrêter un délégué : sa tâche passe « annulée » par la coordinatrice, ses dépendants sont annulés, et son tour
    /// est interrompu par l’interface qui tient sa session. Le rapport de ce tour annulé est ignoré : la coordinatrice
    /// n’est pas relancée. Une tâche arrêtée se relance.
    #[test]
    fn a_stopped_delegate_does_not_relaunch_its_coordinator() {
        let (state, _dir, work) = setup();
        let ids = running_task(&state, &work, "arret", &[("api", &[]), ("ecran", &["api"])]);
        let (api, ecran) = (&ids[0], &ids[1]);
        let stopped = stop_task(&state, "coord", api).unwrap();
        assert_eq!(stopped["cancelledDependents"], json!(["ecran"]));
        assert_eq!(status_of(&state, api), ("cancelled".to_string(), Some(STOPPED_BY_COORDINATOR.to_string())));
        assert_eq!(status_of(&state, ecran).0, "cancelled");

        // L’arrêt part chez l’interface qui tient la session du délégué.
        let held = |conversation: &str| (conversation == "arret-api").then(|| "navigateur".to_string());
        assert!(claim_with(&state, Some("fenetre-cachee"), &[], &[], &held).unwrap().is_empty());
        let stop = claim_with(&state, Some("navigateur"), &[], &[], &held).unwrap();
        assert_eq!((stop[0]["launch"].as_str(), stop[0]["conversation"].as_str()), (Some("stop"), Some("arret-api")));

        // Son tour annulé rend son contrat : ignoré, sans message pour la coordinatrice.
        let reported = report(&state, api, &json!({ "status": "cancelled", "summary": "Tour interrompu." }), "").unwrap();
        assert_eq!(reported["ignored"], true);
        assert!(reported.get("message").is_none());
        assert_eq!(status_of(&state, api), ("cancelled".to_string(), Some(STOPPED_BY_COORDINATOR.to_string())));

        assert!(stop_task(&state, "coord", api).unwrap_err().message.contains("rien à arrêter"));
        // Une tâche pas encore partie s’arrête aussi.
        relaunch(&state, "coord", ecran, None, false).unwrap();
        stop_task(&state, "coord", ecran).unwrap();
        assert_eq!(status_of(&state, ecran).0, "cancelled");
        // Relancée, elle repart dans la conversation de son délégué.
        relaunch(&state, "coord", api, None, false).unwrap();
        assert_eq!(claim(&state, None, &[], &[]).unwrap()[0]["launch"], "continue");
    }

    /// Archiver un délégué l’arrête d’abord ; sa tâche reste lisible, marquée archivée. Il ne se relance plus dans sa
    /// conversation, seulement dans une neuve. Une conversation archivée par l’utilisateur compte aussi.
    #[test]
    fn an_archived_delegate_stays_readable_and_relaunches_fresh() {
        let (state, _dir, work) = setup();
        let ids = running_task(&state, &work, "archive", &[("api", &[]), ("ecran", &[])]);
        let (api, ecran) = (&ids[0], &ids[1]);
        let archived = archive_task(&state, "coord", api).unwrap();
        assert_eq!(archived["stopped"], true);
        let launches = claim(&state, None, std::slice::from_ref(api), &[]).unwrap();
        assert_eq!(
            launches.iter().map(|task| task["launch"].as_str().unwrap()).collect::<Vec<_>>(),
            ["stop", "archive"],
            "arrêt d’abord, puis archivage"
        );
        let listed = status_of_tasks(&state, "coord").unwrap();
        assert_eq!((listed[0]["status"].as_str(), listed[0]["archived"].as_bool()), (Some("cancelled"), Some(true)));
        assert_eq!(listed[1]["archived"], false);
        assert!(relaunch(&state, "coord", api, None, false).unwrap_err().message.contains("fresh"));
        relaunch(&state, "coord", api, Some("Recommence"), true).unwrap();
        assert_eq!(claim(&state, None, &[], &[]).unwrap()[0]["launch"], "start");
        assert_eq!(status_of_tasks(&state, "coord").unwrap()[0]["archived"], false, "une conversation neuve");

        // Archivée par l’utilisateur dans la page Agent.
        report(&state, ecran, &json!({ "status": "success", "summary": "Écran prêt" }), "").unwrap();
        archive_conversation(&state, "archive-ecran");
        assert_eq!(status_of_tasks(&state, "coord").unwrap()[1]["archived"], true);
        assert!(relaunch(&state, "coord", ecran, None, false).is_err());
        // Finie, elle s’archive sans arrêt.
        assert_eq!(archive_task(&state, "coord", ecran).unwrap()["stopped"], false);
    }

    /// Seule la coordinatrice propriétaire agit sur ses tâches ; un délégué n’a jamais ces outils.
    #[test]
    fn only_the_owning_coordinator_drives_its_delegates() {
        let (state, _dir, work) = setup();
        let ids = running_task(&state, &work, "proprio", &[("api", &[])]);
        let id = json!({ "id": ids[0], "instruction": "x" });
        set_coordinator(&state, "autre", true, &work.to_string_lossy(), "espace-de-travail").unwrap();
        for name in ["relaunch_task", "add_to_task", "stop_task", "archive_task"] {
            let refused = call(&state, "autre", name, &id).unwrap().unwrap_err();
            assert!(refused.message.contains("n’appartient pas"), "{name} : {}", refused.message);
            let delegate = call(&state, "proprio-api", name, &id).unwrap().unwrap_err();
            assert!(delegate.message.contains("rien délégué"), "{name} : {}", delegate.message);
        }
        assert_eq!(status_of(&state, &ids[0]).0, "running", "rien n’a bougé");
        assert!(actions_of(&open(&state.space().unwrap()).unwrap(), &ids[0]).unwrap().is_empty());
        assert_eq!(call(&state, "coord", "stop_task", &id).unwrap().unwrap()["stopped"], ids[0].as_str());
    }

    fn module(state: &AppState, id: &str, secret: bool) {
        let manifest = crate::space::api::ModuleManifest {
            id: id.into(),
            name: format!("Module {id}"),
            version: "1.0.0".into(),
            confidentiality: if secret { "secret".into() } else { String::new() },
            ..Default::default()
        };
        state.space().unwrap().write_module(&manifest).unwrap();
    }

    fn setting(state: &AppState, key: &str, value: Value) {
        crate::kernel::app_db::set_setting(&state.app_db.lock().unwrap(), key, &value).unwrap();
    }

    fn code(error: &AppError) -> &str {
        error.detail.as_ref().and_then(|detail| detail["code"].as_str()).unwrap_or_default()
    }

    /// Une tâche portée par un module prend le harnais, le modèle et l’effort réglés pour ce module, avant ceux que la
    /// tâche ou la coordinatrice précisent, et son délégué n’atteint que ce module. Un module absent est refusé.
    #[test]
    fn a_module_task_runs_on_the_module_harness_and_reaches_only_that_module() {
        let (state, _dir, _work) = setup();
        module(&state, "notes", false);
        setting(&state, "agents.module.notes", json!({ "provider": "opencode", "model": "ollama/qwen3", "effort": "high" }));
        let db = open(&state.space().unwrap()).unwrap();
        let batch = json!({ "tasks": [
            { "key": "export", "goal": "Exporter les notes", "module": "notes", "provider": "codex", "model": "gpt-5" },
            { "key": "libre", "goal": "Autre chose" },
        ] });
        // « libre » n’a pas de module : un worker à part, que seule une conversation marquée lance encore (AP-87).
        set_coordinator(&state, "utilisateur", true, &state.space().unwrap().root.to_string_lossy(), "espace-de-travail").unwrap();
        call(&state, "utilisateur", "delegate", &batch).unwrap().unwrap();
        remember_harness(&db, "utilisateur", &harness(Some("claude"), Some("opus"), Some("max"))).unwrap();
        let ready = claim(&state, None, &[], &[]).unwrap();
        assert_eq!(
            ready.iter().map(launched).collect::<Vec<_>>(),
            [(Some("opencode"), Some("ollama/qwen3"), Some("high"), true), (Some("claude"), Some("opus"), Some("max"), true)]
        );
        assert_eq!((ready[0]["module"].as_str(), ready[0]["moduleName"].as_str(), ready[0]["secret"].as_bool()), (Some("notes"), Some("Module notes"), Some(false)));
        assert!(ready[1]["moduleName"].is_null());
        attach(&state, ready[0]["id"].as_str().unwrap(), "delegue-notes").unwrap();
        attach(&state, ready[1]["id"].as_str().unwrap(), "delegue-libre").unwrap();
        let scope = crate::kernel::conversation_scope::scope_of(&state, "delegue-notes").expect("périmètre du module");
        assert_eq!((scope.module.as_str(), scope.only, scope.functions.len()), ("notes", false, 0));
        assert!(crate::kernel::conversation_scope::scope_of(&state, "delegue-libre").is_none(), "sans module, le périmètre de la coordinatrice");
        // Le délégué atteint son module ; une conversation sur un autre modèle aussi (AP-101). Le module devenu secret, sur un
        // modèle secret : elle reçoit la consigne de déléguer.
        crate::ai::ai_secret::guard_module(&state, "delegue-notes", "notes").unwrap();
        crate::ai::ai_secret::guard_module(&state, "utilisateur", "notes").unwrap();
        setting(&state, "ai.secret.models", json!({ "harness": [{ "provider": "opencode", "model": "ollama/qwen3" }] }));
        module(&state, "notes", true);
        let refused = crate::ai::ai_secret::guard_module(&state, "utilisateur", "notes").unwrap_err();
        assert_eq!(code(&refused), "module-model");
        module(&state, "notes", false);
        assert!(
            refused.message.contains("(OpenCode · ollama/qwen3)") && refused.message.contains("`delegate` avec `module: \"notes\"`"),
            "{}",
            refused.message
        );
        // Le modèle imposé par `module.json` passe devant le réglage : c’est celui que la session prendra.
        let mut manifest = state.space().unwrap().module("notes").unwrap();
        manifest.agent.provider = Some("codex".into());
        manifest.agent.model = Some("gpt-5-mini".into());
        state.space().unwrap().write_module(&manifest).unwrap();
        assert_eq!(crate::agents::module_agent::module_harness(&state, "notes"), Some(harness(Some("codex"), Some("gpt-5-mini"), None)));
        let absent = json!({ "tasks": [{ "key": "x", "goal": "y", "module": "inconnu" }] });
        let error = call(&state, "utilisateur", "delegate", &absent).unwrap().unwrap_err();
        assert!(error.message.contains("« inconnu », absent de l’espace"), "{}", error.message);
        // Une coordinatrice de page ne confie que le travail de son module.
        let page = AgentScope { module: "notes".into(), ..AgentScope::default() };
        crate::kernel::app_db::set_agent_scope(&state.app_db.lock().unwrap(), "page", &page).unwrap();
        set_coordinator(&state, "page", true, &_work.to_string_lossy(), "espace-de-travail").unwrap();
        module(&state, "contacts", false);
        let other = json!({ "tasks": [{ "key": "x", "goal": "y", "module": "contacts" }] });
        assert!(delegate(&state, "page", &other).unwrap_err().message.contains("ne confie pas de travail sur « contacts »"));
    }

    /// Module secret : la tâche ne part pas sans modèle secret réglé pour lui. Sur un modèle secret, elle part ; la
    /// coordinatrice publique ne reçoit que le statut, ni résumé ni livrables, et `read_report` lui est refusé.
    #[tokio::test]
    async fn a_secret_module_task_needs_a_secret_model_and_keeps_its_result() {
        let (state, _dir, _work) = setup();
        module(&state, "rh", true);
        let batch = json!({ "tasks": [{ "key": "paie", "goal": "Contrôler la paie", "module": "rh" }] });
        let none = call(&state, "utilisateur", "delegate", &batch).unwrap().unwrap_err();
        assert_eq!(code(&none), "ai-secret", "{}", none.message);
        assert!(none.message.contains("aucun modèle n’est réglé"), "{}", none.message);
        setting(&state, "agents.module.rh", json!({ "provider": "opencode", "model": "ollama/qwen3" }));
        let public = call(&state, "utilisateur", "delegate", &batch).unwrap().unwrap_err();
        assert_eq!(code(&public), "ai-secret");
        assert!(public.message.contains("OpenCode · ollama/qwen3 n’est pas un modèle secret"), "{}", public.message);
        assert_eq!(code(&crate::ai::ai_secret::guard_module(&state, "utilisateur", "rh").unwrap_err()), "ai-secret", "pas de délégué possible");
        setting(&state, "ai.secret.models", json!({ "harness": [{ "provider": "opencode", "model": "ollama/qwen3" }] }));
        let hint = crate::ai::ai_secret::guard_module(&state, "utilisateur", "rh").unwrap_err();
        assert_eq!(code(&hint), "module-model");
        assert!(hint.message.starts_with("Ce module est secret et a son propre modèle"), "{}", hint.message);
        let query = crate::entry::agent_tools::call_tool(&state, "utilisateur", "db_query", &json!({ "module": "rh", "sql": "SELECT 1" })).await.unwrap_err();
        assert_eq!(code(&query), "module-model", "{}", query.message);

        call(&state, "utilisateur", "delegate", &batch).unwrap().unwrap();
        let ready = claim(&state, None, &[], &[]).unwrap();
        assert_eq!(launched(&ready[0]), (Some("opencode"), Some("ollama/qwen3"), None, true));
        assert_eq!(ready[0]["secret"], true);
        let id = ready[0]["id"].as_str().unwrap();
        attach(&state, id, "delegue-rh").unwrap();
        let contract = json!({ "status": "success", "summary": "Salaire de Paul : 4 200 €", "artifacts": [], "questions": ["Et Marie ?"] });
        let reported = report(&state, id, &contract, "Rapport complet : salaires").unwrap();
        let message = reported["message"].as_str().unwrap();
        assert!(message.contains("« paie » : success") && message.contains("le module Module rh est secret"), "{message}");
        assert!(!message.contains("4 200") && !message.contains("Marie") && !message.contains("salaires") && !message.contains("read_report"), "{message}");
        let listed = call(&state, "utilisateur", "task_status", &json!({})).unwrap().unwrap();
        assert_eq!(listed[0]["summary"], "Résultat gardé dans la conversation du délégué : le module Module rh est secret.");
        assert_eq!(listed[0]["questions"], json!([]));
        let read = call(&state, "utilisateur", "read_report", &json!({ "id": id })).unwrap().unwrap_err();
        assert_eq!(code(&read), "ai-secret");
        // L’interface, elle, lit la tâche entière : l’utilisateur ouvre la conversation du délégué.
        let tasks = tasks_of(&open(&state.space().unwrap()).unwrap(), "utilisateur").unwrap();
        assert_eq!(tasks[0]["summary"], "Salaire de Paul : 4 200 €");
    }

    /// AP-25 : Alfred s’arrête pendant un passage qui a délégué. Au redémarrage, plus aucun passage ne tient ses
    /// tâches : elles s’arrêtent au lieu de reprendre sans lui.
    #[test]
    fn the_tasks_of_a_run_left_by_a_stopped_alfred_end_with_it() {
        let (state, _dir, _work) = setup();
        let scope = AgentScope { module: "automatisation:veille".into(), ..AgentScope::default() };
        crate::kernel::app_db::set_agent_scope(&state.app_db.lock().unwrap(), "auto-veille", &scope).unwrap();
        let two = json!({ "tasks": [{ "key": "a", "goal": "x" }, { "key": "b", "goal": "y", "dependsOn": ["a"] }] });
        call(&state, "auto-veille", "delegate", &two).unwrap().unwrap();
        let ready = claim(&state, None, &[], &[]).unwrap();
        attach(&state, ready[0]["id"].as_str().unwrap(), "d-veille").unwrap();
        // Redémarrage : ni passage ouvert, ni tâche partie pendant cette exécution.
        open_passages().lock().unwrap().remove("auto-veille");
        claimed_here().lock().unwrap().remove(ready[0]["id"].as_str().unwrap());
        claim(&state, None, &[], &[]).unwrap();
        let tasks = tasks_of(&open(&state.space().unwrap()).unwrap(), "auto-veille").unwrap();
        assert!(tasks.iter().all(|task| task["status"] == "cancelled"), "{tasks:?}");
        assert_eq!(tasks[0]["summary"], ENDED_WITH_PASSAGE, "{tasks:?}");
        // Le passage suivant a de nouveau ses tâches.
        call(&state, "auto-veille", "delegate", &json!({ "tasks": [{ "key": "c", "goal": "z" }] })).unwrap().unwrap();
    }

    /// Un module sans modèle propre ni secret s’atteint comme avant, depuis n’importe quelle conversation.
    #[test]
    fn a_module_without_its_own_model_is_reached_directly() {
        let (state, _dir, _work) = setup();
        module(&state, "agenda", false);
        crate::ai::ai_secret::guard_module(&state, "utilisateur", "agenda").unwrap();
        crate::ai::ai_secret::guard_reference(&state, "utilisateur", "agenda/lister").unwrap();
        setting(&state, "agents.module.agenda", json!({ "provider": "nimporte" }));
        crate::ai::ai_secret::guard_module(&state, "utilisateur", "agenda").unwrap();
    }
}
