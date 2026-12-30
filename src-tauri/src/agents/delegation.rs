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

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::session::Harness;
use crate::kernel::app_db::{self, AgentScope};
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::space::Space;
use crate::kernel::state::AppState;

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
/// Colonnes ajoutées après coup (héritage du harnais, reprises) : une table d’avant les reçoit.
const ADDED_COLUMNS: &[(&str, &str, &str)] = &[
    ("_alfred_agent_coordinators", "provider", "TEXT"),
    ("_alfred_agent_coordinators", "model", "TEXT"),
    ("_alfred_agent_coordinators", "effort", "TEXT"),
    ("_alfred_agent_tasks", "effort", "TEXT"),
    ("_alfred_agent_tasks", "resumes", "INTEGER NOT NULL DEFAULT 0"),
    // Actions de la coordinatrice que la coquille doit exécuter (`Action`, en JSON).
    ("_alfred_agent_tasks", "actions", "TEXT"),
    // Consigne envoyée au délégué relancé dans sa conversation.
    ("_alfred_agent_tasks", "instruction", "TEXT"),
    // Conversation du délégué archivée par la coordinatrice.
    ("_alfred_agent_tasks", "archived", "INTEGER NOT NULL DEFAULT 0"),
    // Module dont la tâche porte le travail : son harnais, son modèle, son périmètre (`module`).
    ("_alfred_agent_tasks", "module", "TEXT"),
    // Agent d’Alfred qui mène la tâche (`send_to_agent`, AP-8) : sa conversation est la sienne. Pour le délégué d’un
    // agent à fiche, cet agent lui-même (AP-22).
    ("_alfred_agent_tasks", "agent", "TEXT"),
    // Automatisation dont un passage a confié la tâche (AP-25), ou `tache:<id>` du délégué qui l’a confiée ;
    // `passage_done` quand ce passage ou cette tâche a fini.
    ("_alfred_agent_tasks", "passage", "TEXT"),
    ("_alfred_agent_tasks", "passage_done", "INTEGER NOT NULL DEFAULT 0"),
    // Mission menée dans le fil unique de son agent (AP-46) : `conversation` est ce fil, pas celle d’un délégué.
    ("_alfred_agent_tasks", "in_thread", "INTEGER NOT NULL DEFAULT 0"),
    // Tour de la coordinatrice qui a confié la tâche : arrêter Alfred suit la chaîne par lui (AP-80). Absent : la
    // tâche n’est rattachée à aucune mission.
    ("_alfred_agent_tasks", "asked_in", "TEXT"),
    // Coordinatrice marquée par l’utilisateur ou par une page (`agents.coordinator.set`), et non devenue coordinatrice à
    // sa première mission : seule elle lance encore des workers en conversations à part (AP-87).
    ("_alfred_agent_coordinators", "marked", "INTEGER NOT NULL DEFAULT 0"),
];

fn open(space: &Space) -> AppResult<Connection> {
    let db = space.open_database()?;
    // `provider`, `model`, `effort` : le harnais de la coordinatrice (`remember_harness`), ce que la tâche précise.
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS _alfred_agent_coordinators (
           conversation TEXT PRIMARY KEY, cwd TEXT NOT NULL, max_mode TEXT NOT NULL, since INTEGER NOT NULL,
           provider TEXT, model TEXT, effort TEXT);
         CREATE TABLE IF NOT EXISTS _alfred_agent_tasks (
           id TEXT PRIMARY KEY, coordinator TEXT NOT NULL, request_id TEXT, key TEXT NOT NULL, goal TEXT NOT NULL,
           cwd TEXT NOT NULL, mode TEXT NOT NULL, depends TEXT NOT NULL, provider TEXT, model TEXT,
           status TEXT NOT NULL, conversation TEXT, summary TEXT, report TEXT, artifacts TEXT, questions TEXT,
           position INTEGER NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, effort TEXT);
         CREATE INDEX IF NOT EXISTS _alfred_agent_tasks_coordinator ON _alfred_agent_tasks (coordinator, position);",
    )?;
    for (table, column, kind) in ADDED_COLUMNS {
        let query = format!("SELECT 1 FROM pragma_table_info('{table}') WHERE name = ?1");
        if !db.prepare(&query)?.exists([column])? {
            db.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {kind};"))?;
        }
    }
    Ok(db)
}

/// Modes d’un délégué : ceux des agents de page.
fn valid_mode(mode: &str) -> bool {
    matches!(mode, "complet" | "espace-de-travail")
}

fn autonomy_of(mode: &str) -> &'static str {
    if mode == "complet" {
        "auto"
    } else {
        "workspace"
    }
}

/// Une conversation est-elle la tâche déléguée d’une autre ? Le fil d’un agent qui mène une mission (AP-46) n’en est
/// pas une : il reste son fil, avec ses droits.
fn is_delegate(db: &Connection, conversation: &str) -> AppResult<bool> {
    Ok(db
        .query_row("SELECT 1 FROM _alfred_agent_tasks WHERE conversation = ?1 AND in_thread = 0", [conversation], |_| Ok(()))
        .optional()?
        .is_some())
}

/// Marque (ou démarque) une conversation coordinatrice. `cwd` est son dossier de travail : les dossiers des tâches
/// en sont des sous-dossiers, sauf dossier accordé au module. `max_mode` borne le mode de ses délégués.
pub fn set_coordinator(state: &AppState, conversation: &str, on: bool, cwd: &str, max_mode: &str) -> AppResult<()> {
    record_coordinator(state, conversation, on, cwd, max_mode, true)
}

fn record_coordinator(state: &AppState, conversation: &str, on: bool, cwd: &str, max_mode: &str, marked: bool) -> AppResult<()> {
    let db = open(&state.space()?)?;
    if !on {
        db.execute("DELETE FROM _alfred_agent_coordinators WHERE conversation = ?1", [conversation])?;
        return Ok(());
    }
    if !valid_mode(max_mode) {
        return Err(AppError::new("Mode inconnu."));
    }
    if !Path::new(cwd).is_dir() {
        return Err(AppError::new("Le dossier de la coordinatrice est introuvable."));
    }
    db.execute(
        "INSERT INTO _alfred_agent_coordinators (conversation, cwd, max_mode, since, marked) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (conversation) DO UPDATE SET cwd = excluded.cwd, max_mode = excluded.max_mode,
           marked = max(marked, excluded.marked)",
        params![conversation, cwd, max_mode, crate::kernel::clock::now_millis(), marked],
    )?;
    Ok(())
}

/// La conversation reçoit-elle les outils de délégation ? Oui, sauf une page que son module n’a pas lancée coordinatrice.
/// Un délégué et un passage d’automatisation délèguent aussi.
pub fn may_delegate(state: &AppState, conversation: &str) -> bool {
    if is_coordinator(state, conversation) {
        return true;
    }
    let scope = crate::kernel::conversation_scope::scope_of(state, conversation);
    (scope.is_none() || passage_of(scope.as_ref()).is_some()) && state.try_space().is_some()
}

/// Automatisation dont un passage tient la conversation de ce périmètre (`automatisation:<id>`, suivi d’un suffixe
/// pour une revue).
fn passage_of(scope: Option<&AgentScope>) -> Option<String> {
    let rest = scope?.module.strip_prefix("automatisation:")?;
    Some(rest.split(':').next().unwrap_or(rest).to_owned()).filter(|id| !id.is_empty())
}

/// La conversation est-elle la tâche déléguée d’une autre ? (`false` sans espace.)
pub fn is_delegate_conversation(state: &AppState, conversation: &str) -> bool {
    state.try_space().and_then(|space| open(&space).ok()).is_some_and(|db| is_delegate(&db, conversation).unwrap_or(false))
}

/// Conversations des délégués de l’espace, sauf les fils d’agents et les tâches portées par un module.
pub fn delegate_conversations(state: &AppState) -> AppResult<Vec<String>> {
    let db = open(&state.space()?)?;
    let mut statement =
        db.prepare("SELECT conversation FROM _alfred_agent_tasks WHERE conversation IS NOT NULL AND in_thread = 0 AND module IS NULL")?;
    let rows = statement.query_map([], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Tâche que mène cette conversation de délégué (pas le fil d’un agent).
fn task_of(state: &AppState, conversation: &str) -> Option<String> {
    let db = open(&state.try_space()?).ok()?;
    db.query_row(
        "SELECT id FROM _alfred_agent_tasks WHERE conversation = ?1 AND in_thread = 0 ORDER BY created_at DESC LIMIT 1",
        [conversation],
        |row| row.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

/// Conversation à qui parle un délégué : la coordinatrice en haut de la chaîne, que l’utilisateur lit.
pub fn root_coordinator(state: &AppState, conversation: &str) -> Option<String> {
    let mut current = conversation.to_owned();
    let mut seen = HashSet::new();
    while is_delegate_conversation(state, &current) && seen.insert(current.clone()) {
        current = coordinator_of(state, &current)?;
    }
    (current != conversation).then_some(current)
}

/// Coordinatrice qui a confié sa tâche à cette conversation ; pour le fil d’un agent, seulement tant que la mission
/// travaille.
pub fn coordinator_of(state: &AppState, conversation: &str) -> Option<String> {
    let db = open(&state.try_space()?).ok()?;
    db.query_row(
        "SELECT coordinator FROM _alfred_agent_tasks
         WHERE conversation = ?1 AND (in_thread = 0 OR status IN ('running', 'interrupted')) ORDER BY created_at DESC LIMIT 1",
        [conversation],
        |row| row.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

/// Pour les tests des autres domaines : la tâche `id` a été confiée pendant `turn`.
#[cfg(test)]
pub fn test_asked_in(state: &AppState, id: &str, turn: &str) {
    open(&state.space().unwrap()).unwrap().execute("UPDATE _alfred_agent_tasks SET asked_in = ?2 WHERE id = ?1", [id, turn]).unwrap();
}

/// Pour les tests des autres domaines : `conversation` mène une tâche de `coordinator`.
#[cfg(test)]
pub fn test_entrust(state: &AppState, coordinator: &str, conversation: &str) {
    open(&state.space().unwrap())
        .unwrap()
        .execute(
            "INSERT INTO _alfred_agent_tasks (id, coordinator, key, goal, cwd, mode, depends, status, conversation, position, created_at, updated_at)
             VALUES (?2, ?1, 'page', 'Une page', '', 'espace-de-travail', '[]', 'running', ?2, 0, 0, 0)",
            [coordinator, conversation],
        )
        .unwrap();
}

/// Conversation lancée par une page ou tâche déléguée : personne n’y répond, sauf si l’utilisateur y écrit.
pub fn runs_for_another(state: &AppState, conversation: &str) -> bool {
    crate::kernel::conversation_scope::scope_of(state, conversation).is_some()
        || state.try_space().and_then(|space| open(&space).ok()).is_some_and(|db| is_delegate(&db, conversation).unwrap_or(false))
}

/// Toute conversation ouverte par l’utilisateur devient coordinatrice à son premier `delegate`, sans qu’il la marque :
/// son dossier de travail, et des délégués dans son mode (« Ne jamais demander » : `complet`, sinon `espace-de-travail`).
fn ensure_coordinator(state: &AppState, conversation: &str) -> AppResult<()> {
    if is_coordinator(state, conversation) {
        return Ok(());
    }
    let scope = crate::kernel::conversation_scope::scope_of(state, conversation);
    let passage = passage_of(scope.as_ref()).is_some();
    if scope.is_some() && !passage {
        return Err(AppError::new("Une conversation lancée par une page ne répartit le travail que si la page l’a lancée avec `coordinator: true`."));
    }
    let space = state.space()?;
    let cwd = crate::agents::session::cwd_of(state, conversation).unwrap_or_else(|| space.root.to_string_lossy().to_string());
    // Ses délégués prennent son mode, passage compris (AP-68 ; plafond du passage retiré le 2026-12-22).
    let max_mode = if crate::agents::consents::full(state, conversation) { "complet" } else { "espace-de-travail" };
    record_coordinator(state, conversation, true, &cwd, max_mode, false)?;
    state.emit("agent:coordinator", json!({ "conversation": conversation, "maxMode": max_mode }));
    Ok(())
}

pub fn is_coordinator(state: &AppState, conversation: &str) -> bool {
    state.try_space().and_then(|space| open(&space).ok()).is_some_and(|db| {
        db.query_row("SELECT 1 FROM _alfred_agent_coordinators WHERE conversation = ?1", [conversation], |_| Ok(()))
            .optional()
            .ok()
            .flatten()
            .is_some()
    })
}

/// Garde le harnais de la coordinatrice : ses tâches le reprennent même quand sa session est fermée.
fn remember_harness(db: &Connection, coordinator: &str, harness: &Harness) -> AppResult<()> {
    db.execute(
        "UPDATE _alfred_agent_coordinators SET provider = ?2, model = ?3, effort = ?4 WHERE conversation = ?1",
        params![coordinator, harness.provider, harness.model, harness.effort],
    )?;
    Ok(())
}

/// Harnais de la coordinatrice : celui de sa session ouverte (gardé au passage), sinon le dernier gardé ; `None` tant
/// qu’aucun n’est connu.
fn coordinator_harness(state: &AppState, db: &Connection, coordinator: &str) -> Option<Harness> {
    if let Some(live) = super::session::harness_of(state, coordinator) {
        let _ = remember_harness(db, coordinator, &live);
        return Some(live);
    }
    db.query_row(
        "SELECT provider, model, effort FROM _alfred_agent_coordinators WHERE conversation = ?1 AND provider IS NOT NULL",
        [coordinator],
        |row| Ok(Harness { provider: row.get(0)?, model: row.get(1)?, effort: row.get(2)? }),
    )
    .optional()
    .ok()
    .flatten()
}

/// Harnais d’un délégué : ce que sa tâche précise l’emporte, le reste vient de la coordinatrice. Le modèle ne se
/// reprend que sur le même harnais, l’effort que pour le même modèle : un effort dépend du modèle (OpenCode refuse
/// celui que le modèle n’offre pas). Le booléen dit si le délégué garde le modèle de la coordinatrice : la coquille
/// prend alors modèle et effort tels quels, même absents (choix par défaut du CLI), sans les choix des réglages.
fn resolved(task: &Harness, coordinator: Option<&Harness>) -> (Harness, bool) {
    let Some(coordinator) = coordinator.filter(|coordinator| coordinator.provider.is_some()) else {
        return (task.clone(), false);
    };
    let provider = task.provider.clone().or_else(|| coordinator.provider.clone());
    let same_provider = provider == coordinator.provider;
    let model = if task.model.is_some() || !same_provider { task.model.clone() } else { coordinator.model.clone() };
    let same_model = same_provider && model == coordinator.model;
    let effort = if task.effort.is_some() || !same_model { task.effort.clone() } else { coordinator.effort.clone() };
    (Harness { provider, model, effort }, same_model)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TaskInput {
    key: String,
    goal: String,
    /// Sous-dossier du dossier de la coordinatrice.
    #[serde(default)]
    path: Option<String>,
    /// Dossier accordé au module de la coordinatrice (agent de page) : `{ id, path? }`.
    #[serde(default)]
    folder: Option<Value>,
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    depends_on: Vec<String>,
    /// Harnais, modèle et effort ; absents, ceux de la coordinatrice (`resolved`).
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    effort: Option<String>,
    /// Module dont la tâche porte le travail : le délégué prend son harnais, son modèle et son effort, et n’atteint
    /// que lui (`module_task_harness`, `attach`).
    #[serde(default)]
    module: Option<String>,
    /// Agent d’Alfred qui mène la tâche (`agent_roster.rs`) : son harnais par défaut, ses consignes, sa conversation.
    #[serde(default)]
    agent: Option<String>,
}

/// Nom d’un module, pour l’utilisateur ; son identifiant s’il n’en a pas.
fn module_name(state: &AppState, module: &str) -> String {
    state
        .try_space()
        .and_then(|space| space.module(module).ok())
        .map(|manifest| manifest.name)
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| module.to_owned())
}

/// Harnais d’une tâche portée par un module : celui du module (`module_agent::module_harness`), qui l’emporte sur ce
/// que la tâche ou la coordinatrice précisent ; `None` si le module n’en a pas. Un module secret demande un modèle
/// secret réglé pour lui : sinon la tâche ne part pas (`ai-secret`).
fn module_task_harness(state: &AppState, module: &str) -> AppResult<Option<Harness>> {
    let harness = crate::agents::module_agent::module_harness(state, module);
    if state.port::<dyn crate::ai::api::Secrecy>().module_secret(state, module) {
        let Some(own) = &harness else {
            return Err(crate::ai::api::refused(module, crate::kernel::i18n::fr("aucun modèle n’est réglé pour lui, la tâche ne part pas.")));
        };
        let provider = own.provider.as_deref().unwrap_or_default();
        if !state.port::<dyn crate::ai::api::Secrecy>().harness_secret(state, provider, own.model.as_deref()) {
            let title = state.port::<dyn crate::ai::api::Secrecy>().harness_title(provider, own.model.as_deref());
            return Err(crate::ai::api::refused(module, &crate::kernel::i18n::fr(format!("{title} n’est pas un modèle secret, la tâche ne part pas."))));
        }
    }
    Ok(harness)
}

/// Résultat d’une tâche que la coordinatrice ne voit pas : celle d’un module secret, quand elle ne tourne pas sur un
/// modèle secret. Rend la phrase qui le remplace.
fn kept_result(state: &AppState, coordinator: &str, module: Option<&str>) -> Option<String> {
    let module = module?;
    if !state.port::<dyn crate::ai::api::Secrecy>().module_secret(state, module) || state.port::<dyn crate::ai::api::Secrecy>().conversation_secret(state, coordinator) {
        return None;
    }
    Some(format!("Résultat gardé dans la conversation du délégué : le module {} est secret.", module_name(state, module)))
}

/// Tâches telles que la coordinatrice les lit : le résultat d’un module secret n’y est pas (`kept_result`).
fn masked(state: &AppState, coordinator: &str, mut tasks: Vec<Value>) -> Vec<Value> {
    for task in &mut tasks {
        if let Some(kept) = kept_result(state, coordinator, task["module"].as_str()) {
            if !task["summary"].is_null() {
                task["summary"] = json!(kept);
            }
            task["artifacts"] = json!([]);
            task["questions"] = json!([]);
        }
    }
    tasks
}

/// Ordre topologique des clés ; une dépendance inconnue ou un cycle refuse tout le lot.
fn topological(tasks: &[TaskInput]) -> AppResult<Vec<usize>> {
    let index: HashMap<&str, usize> = tasks.iter().enumerate().map(|(i, task)| (task.key.as_str(), i)).collect();
    let mut state = vec![0_u8; tasks.len()];
    let mut order = Vec::new();
    fn visit(i: usize, tasks: &[TaskInput], index: &HashMap<&str, usize>, state: &mut [u8], order: &mut Vec<usize>) -> AppResult<()> {
        match state[i] {
            2 => return Ok(()),
            1 => return Err(AppError::new(format!("Les dépendances forment une boucle autour de « {} ».", tasks[i].key))),
            _ => {}
        }
        state[i] = 1;
        for dependency in &tasks[i].depends_on {
            let &j = index.get(dependency.as_str()).ok_or_else(|| {
                AppError::new(format!("La tâche « {} » dépend de « {dependency} », absente du lot.", tasks[i].key))
            })?;
            visit(j, tasks, index, state, order)?;
        }
        state[i] = 2;
        order.push(i);
        Ok(())
    }
    for i in 0..tasks.len() {
        visit(i, tasks, &index, &mut state, &mut order)?;
    }
    Ok(order)
}

fn task_row(row: &rusqlite::Row) -> rusqlite::Result<Value> {
    let parse = |text: Option<String>| text.and_then(|text| serde_json::from_str::<Value>(&text).ok());
    Ok(json!({
        "id": row.get::<_, String>(0)?,
        "coordinator": row.get::<_, String>(1)?,
        "key": row.get::<_, String>(2)?,
        "goal": row.get::<_, String>(3)?,
        "cwd": row.get::<_, String>(4)?,
        "mode": row.get::<_, String>(5)?,
        "dependsOn": parse(Some(row.get::<_, String>(6)?)).unwrap_or(json!([])),
        "provider": row.get::<_, Option<String>>(7)?,
        "model": row.get::<_, Option<String>>(8)?,
        "status": row.get::<_, String>(9)?,
        "conversation": row.get::<_, Option<String>>(10)?,
        "summary": row.get::<_, Option<String>>(11)?,
        "artifacts": parse(row.get(12)?).unwrap_or(json!([])),
        "questions": parse(row.get(13)?).unwrap_or(json!([])),
        "effort": row.get::<_, Option<String>>(14)?,
        "archived": row.get::<_, Option<i64>>(15)?.unwrap_or(0) != 0,
        "module": row.get::<_, Option<String>>(16)?,
        "agent": row.get::<_, Option<String>>(17)?,
        "thread": row.get::<_, i64>(18)? != 0,
    }))
}

const TASK_COLUMNS: &str = "id, coordinator, key, goal, cwd, mode, depends, provider, model, status, conversation, \
     summary, artifacts, questions, effort, archived, module, agent, in_thread";

/// La mission part-elle dans le fil unique de son agent (AP-46) ? Oui quand Alfred la confie à un autre agent. Non pour
/// le délégué d’un agent (lui-même), un travail tenu à un module, ou une coordinatrice bornée (page, automatisation) :
/// leur périmètre ne se pose pas sur un fil.
fn goes_to_thread(state: &AppState, task: &Value) -> bool {
    let coordinator = task["coordinator"].as_str().unwrap_or_default();
    task["module"].is_null()
        && task["agent"].as_str().is_some_and(|agent| agent != crate::agents::agent_roster::agent_of(state, coordinator))
        && crate::kernel::conversation_scope::scope_of(state, coordinator).is_none()
}

fn tasks_of(db: &Connection, coordinator: &str) -> AppResult<Vec<Value>> {
    let mut statement = db.prepare(&format!(
        "SELECT {TASK_COLUMNS} FROM _alfred_agent_tasks WHERE coordinator = ?1 ORDER BY position"
    ))?;
    let rows = statement.query_map([coordinator], task_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Dossier d’une tâche : un sous-dossier de la coordinatrice, ou un dossier accordé au module qui l’a lancée.
/// `anywhere` : la coordinatrice est en « Ne jamais demander », son harnais ne borne pas ses dossiers ; `path` peut
/// alors être un chemin absolu.
fn task_dir(state: &AppState, scope: Option<&AgentScope>, root: &Path, anywhere: bool, task: &TaskInput) -> AppResult<PathBuf> {
    if let Some(folder) = &task.folder {
        let scope = scope.ok_or_else(|| {
            AppError::new("Un dossier accordé (`folder`) ne vaut que pour une coordinatrice lancée par une page ; utilise `path`.")
        })?;
        let id = folder["id"].as_str().ok_or_else(|| AppError::new("`folder` demande son `id`."))?;
        return state.port::<dyn crate::accounts::api::Folders>().resolve_dir(state, &scope.module, id, folder["path"].as_str());
    }
    if let Some(asked) = task.path.as_deref().map(Path::new).filter(|_| anywhere && scope.is_none()) {
        let asked = root.join(asked);
        if !asked.is_dir() {
            return Err(AppError::new(format!("La tâche « {} » vise un dossier introuvable.", task.key)));
        }
        return Ok(crate::accounts::api::plain(&asked.canonicalize()?));
    }
    // `resolve` attend une racine déjà résolue (liens symboliques, `/var` → `/private/var` sous macOS).
    let root = root.canonicalize().map_err(|_| AppError::new("Le dossier de la coordinatrice est introuvable."))?;
    let path = crate::accounts::api::resolve(&root, task.path.as_deref().unwrap_or_default())?;
    if !path.is_dir() {
        return Err(AppError::new(format!("La tâche « {} » vise un dossier introuvable.", task.key)));
    }
    Ok(crate::accounts::api::plain(&path))
}

/// Ce qui borne les délégués d’une coordinatrice (AP-22 à AP-25).
struct Perimeter {
    /// Agent à fiche de la coordinatrice : chacun de ses délégués est cet agent, dans son périmètre.
    agent: Option<String>,
    /// Automatisation dont un passage délègue, ou `tache:<id>` d’un délégué qui délègue : personne ne les relance.
    passage: Option<String>,
    /// La conversation confie une tâche à un autre agent : toute conversation, sauf une page (passage obligé par Alfred
    /// retiré le 2026-12-22, `docs/garde-fous.md`).
    entrusts: bool,
}

impl Perimeter {
    fn of(state: &AppState, coordinator: &str, scope: Option<&AgentScope>) -> Self {
        let agent = crate::agents::agent_roster::agent_of(state, coordinator);
        let fiche = agent != crate::agents::agent_roster::ALFRED && agent != crate::agents::agent_roster::BUILDER;
        Perimeter {
            entrusts: scope.is_none() || passage_of(scope).is_some(),
            passage: passage_of(scope).or_else(|| task_of(state, coordinator).map(|id| format!("{BY_DELEGATE}{id}"))),
            agent: fiche.then_some(agent),
        }
    }

    /// Agent à qui la coordinatrice confie la tâche, s’il n’est ni Alfred ni elle-même.
    fn entrusted<'a>(&self, task: &'a TaskInput) -> Option<&'a str> {
        let agent = task.agent.as_deref()?;
        (self.entrusts && agent != crate::agents::agent_roster::ALFRED && self.agent.as_deref() != Some(agent)).then_some(agent)
    }

    /// Une page ne sort pas de son module : elle ne confie rien à un agent de l’équipe. Rien d’autre n’est refusé.
    fn check(&self, task: &TaskInput) -> AppResult<()> {
        match task.agent.as_deref().filter(|agent| !self.entrusts && self.agent.as_deref() != Some(*agent)) {
            Some(agent) => Err(AppError::new(format!(
                "« {} » : une conversation lancée par une page ne confie pas de tâche à l’agent « {agent} ». Retire `agent`.",
                task.key
            ))),
            None => Ok(()),
        }
    }
}

/// Coordinatrices dont un passage d’automatisation délègue pendant cette exécution d’Alfred. Une tâche d’un passage
/// qui n’y est pas vient d’une exécution arrêtée : son passage est fini.
fn open_passages() -> &'static Mutex<HashSet<String>> {
    static OPEN: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    OPEN.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Refus d’un délégué sur un modèle public quand sa coordinatrice tourne sur un modèle secret : ce qu’elle lui
/// confie pourrait venir d’un module secret. Sans harnais précisé, le délégué prend celui de la coordinatrice.
fn public_after_secret(state: &AppState, coordinator: &Harness, delegate: &Harness) -> Option<String> {
    let secret = |harness: &Harness| {
        harness.provider.as_deref().is_some_and(|provider| state.port::<dyn crate::ai::api::Secrecy>().harness_secret(state, provider, harness.model.as_deref()))
    };
    if !secret(coordinator) || delegate.provider.is_none() || secret(delegate) {
        return None;
    }
    let provider = delegate.provider.as_deref().unwrap_or_default();
    Some(crate::kernel::i18n::fr(format!(
        "ta conversation tourne sur un modèle secret, et {} n’en est pas un.",
        state.port::<dyn crate::ai::api::Secrecy>().harness_title(provider, delegate.model.as_deref())
    )))
}

/// Fin d’un passage d’automatisation (AP-25), quelle que soit son issue : ses tâches encore au travail s’arrêtent,
/// comme par `stop_task`. Rend le nombre de tâches arrêtées.
pub fn passage_ended(state: &AppState, conversation: &str) -> usize {
    if let Ok(mut open) = open_passages().lock() {
        open.remove(conversation);
    }
    let Some(db) = state.try_space().and_then(|space| open(&space).ok()) else { return 0 };
    let stopped = end_passage_tasks(&db, conversation, ENDED_WITH_PASSAGE).unwrap_or(0);
    state.emit("agent:tasks", json!({ "coordinator": conversation }));
    stopped
}

/// Fin de la tâche d’un délégué : ce qu’il a confié et qui travaille encore s’arrête.
fn delegate_ended(state: &AppState, db: &Connection, conversation: &str) -> AppResult<()> {
    if let Ok(mut open) = open_passages().lock() {
        open.remove(conversation);
    }
    if end_passage_tasks(db, conversation, ENDED_WITH_DELEGATE)? > 0 {
        state.emit("agent:tasks", json!({ "coordinator": conversation }));
    }
    Ok(())
}

/// Arrête les tâches d’un passage de `coordinator` qui travaillent encore, et clôt ce passage.
fn end_passage_tasks(db: &Connection, coordinator: &str, reason: &str) -> AppResult<usize> {
    let ids: Vec<String> = {
        let mut statement = db.prepare(
            "SELECT id FROM _alfred_agent_tasks WHERE coordinator = ?1 AND passage IS NOT NULL AND passage_done = 0
             ORDER BY position",
        )?;
        let rows = statement.query_map([coordinator], |row| row.get(0))?;
        rows.collect::<Result<_, _>>()?
    };
    let mut stopped = 0;
    for id in &ids {
        if stop_one(db, coordinator, id)?.is_some() {
            db.execute("UPDATE _alfred_agent_tasks SET summary = ?2 WHERE id = ?1", params![id, reason])?;
            stopped += 1;
        }
    }
    db.execute(
        "UPDATE _alfred_agent_tasks SET passage_done = 1 WHERE coordinator = ?1 AND passage IS NOT NULL AND passage_done = 0",
        [coordinator],
    )?;
    Ok(stopped)
}

/// Mode d’exécution d’un délégué : celui de sa coordinatrice (AP-68), lu dans sa session, sinon dans sa conversation
/// enregistrée, sinon le mode par défaut. Une limite que l’utilisateur a choisie (« Écrire dans son dossier », « Accord à
/// chaque action ») suit donc aussi. Une page et un module gardent le leur : `None`.
fn inherited_autonomy(state: &AppState, coordinator: &str) -> Option<&'static str> {
    use crate::agents::session::Autonomy;
    if crate::kernel::conversation_scope::scope_of(state, coordinator).is_some_and(|scope| !super::unattended::is_run_scope(&scope)) {
        return None;
    }
    if let Some(live) = crate::agents::consents::autonomy(state, coordinator) {
        return Some(match live {
            Autonomy::Strict => "strict",
            Autonomy::Ask => "ask",
            Autonomy::Workspace => "workspace",
            Autonomy::Auto => "auto",
        });
    }
    let stored = crate::agents::consents::stored_autonomy(state, coordinator);
    Some(["strict", "workspace", "auto"].into_iter().find(|known| *known == stored).unwrap_or("ask"))
}

/// `delegate` : valide tout le lot, puis l’enregistre ; les tâches sans dépendance sont prêtes à partir.
pub fn delegate(state: &AppState, coordinator: &str, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    let db = open(&space)?;
    let (root, max_mode, marked): (String, String, bool) = db
        .query_row("SELECT cwd, max_mode, marked FROM _alfred_agent_coordinators WHERE conversation = ?1", [coordinator], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .optional()?
        .ok_or_else(|| AppError::new("Cette conversation ne répartit pas le travail : l’utilisateur doit la désigner coordinatrice."))?;
    let request_id: Option<String> = opt_arg(args, "requestId")?;
    if let Some(request) = &request_id {
        let known: i64 = db.query_row(
            "SELECT count(*) FROM _alfred_agent_tasks WHERE coordinator = ?1 AND request_id = ?2",
            params![coordinator, request],
            |row| row.get(0),
        )?;
        if known > 0 {
            let tasks: Vec<Value> = masked(state, coordinator, tasks_of(&db, coordinator)?);
            return Ok(json!({ "repeated": true, "tasks": tasks }));
        }
    }
    let tasks: Vec<TaskInput> = arg(args, "tasks")?;
    let scope = crate::kernel::conversation_scope::scope_of(state, coordinator);
    // Seule une page tient ses délégués à son module ; un passage d’automatisation a les droits de son agent.
    let page = scope.as_ref().filter(|scope| passage_of(Some(scope)).is_none());
    if tasks.is_empty() {
        return Err(AppError::new("Le lot est vide : donne au moins une tâche."));
    }
    let mut keys = BTreeSet::new();
    for task in &tasks {
        if task.key.trim().is_empty() || task.key.len() > 60 || !keys.insert(task.key.as_str()) {
            return Err(AppError::new(format!("Clé de tâche vide, trop longue ou en double : « {} ».", task.key)));
        }
        if task.goal.trim().is_empty() || task.goal.len() > 20_000 {
            return Err(AppError::new(format!("L’objectif de « {} » est vide ou trop long.", task.key)));
        }
        let mode = task.mode.as_deref().unwrap_or("espace-de-travail");
        if !valid_mode(mode) {
            return Err(AppError::new(format!("Mode inconnu pour « {} » : « complet » ou « espace-de-travail ».", task.key)));
        }
        // Hors d’une page, un mode au-dessus de celui de la coordinatrice prend le sien, sans refus.
        if mode == "complet" && max_mode != "complet" && page.is_some() {
            return Err(AppError::new(format!("« {} » ne peut pas être en mode complet : la coordinatrice ne l’est pas.", task.key)));
        }
        if let Some(provider) = &task.provider {
            if !crate::agents::PROVIDERS.contains(&provider.as_str()) {
                return Err(AppError::new(format!("Harnais inconnu pour « {} ».", task.key)));
            }
        }
        if let Some(model) = &task.model {
            super::simple_value("modèle", model)?;
        }
        if let Some(effort) = &task.effort {
            super::simple_value("effort", effort)?;
        }
    }
    let order = topological(&tasks)?;
    let perimeter = Perimeter::of(state, coordinator, scope.as_ref());
    for task in &tasks {
        perimeter.check(task)?;
    }
    // Dans un fil, un worker est plutôt un sous-agent natif (AP-87) : la réponse le conseille, la tâche part quand même.
    let native = scope.is_none()
        && !marked
        && tasks.iter().any(|task| perimeter.entrusted(task).is_none() && task.module.is_none());
    if perimeter.passage.is_some() {
        open_passages().lock().map_err(|_| AppError::new("La délégation est indisponible."))?.insert(coordinator.to_owned());
    }
    // Tâche confiée par Alfred à un autre agent : il peut travailler, et son harnais vaut pour ce que la tâche ne
    // précise pas. Le délégué d’un agent à fiche (lui-même) garde le harnais de sa coordinatrice.
    let mut agents: Vec<Option<Harness>> = Vec::new();
    for task in &tasks {
        agents.push(match perimeter.entrusted(task) {
            Some(agent) => {
                let definition = crate::agents::agent_roster::usable(state, agent)?.definition;
                Some(Harness { provider: definition.provider, model: definition.model, effort: definition.effort })
            }
            None => None,
        });
    }
    // Tâche portée par un module : il existe, la coordinatrice l’atteint, et son harnais est celui du module.
    let mut harnesses: Vec<Option<Harness>> = Vec::new();
    for task in &tasks {
        let Some(module) = &task.module else {
            harnesses.push(None);
            continue;
        };
        if space.module(module).is_err() {
            return Err(AppError::new(format!(
                "La tâche « {} » vise le module « {module} », absent de l’espace : `alfred api` liste les modules.",
                task.key
            )));
        }
        if let Some(scope) = page.filter(|scope| &scope.module != module) {
            return Err(AppError::new(format!(
                "Cette conversation a été lancée par le module « {} » : elle ne confie pas de travail sur « {module} ».",
                scope.module
            )));
        }
        harnesses.push(module_task_harness(state, module)?);
    }
    let mut dirs = Vec::new();
    for task in &tasks {
        dirs.push(task_dir(state, page, Path::new(&root), max_mode == "complet", task)?);
    }
    // Harnais, modèle et effort de chaque tâche : le module l’emporte sur la tâche, puis l’agent qui la mène si ni
    // le module ni la tâche n’en précisent un. Rien : ceux de la coordinatrice, au départ (`resolved`).
    let mut chosen: Vec<Harness> = Vec::new();
    for (i, task) in tasks.iter().enumerate() {
        let own = harnesses[i].as_ref();
        let pick = |module: Option<&Option<String>>, asked: &Option<String>| module.cloned().unwrap_or_else(|| asked.clone());
        let mut harness = Harness {
            provider: pick(own.map(|own| &own.provider), &task.provider),
            model: pick(own.map(|own| &own.model), &task.model),
            effort: pick(own.map(|own| &own.effort), &task.effort),
        };
        if let (None, None, Some(agent)) = (own, &harness.provider, agents[i].as_ref()) {
            if agent.provider.is_some() {
                harness = agent.clone();
            }
        }
        chosen.push(harness);
    }
    // Coordinatrice sur un modèle secret : aucun délégué sur un modèle public (AP-22).
    if let Some(coordinator_harness) = coordinator_harness(state, &db, coordinator) {
        for (i, task) in tasks.iter().enumerate() {
            if let Some(refused) = public_after_secret(state, &coordinator_harness, &chosen[i]) {
                return Err(AppError::new(format!("La tâche « {} » ne part pas : {refused}", task.key)));
            }
        }
    }
    let start: i64 = db.query_row(
        "SELECT coalesce(max(position), 0) FROM _alfred_agent_tasks WHERE coordinator = ?1",
        [coordinator],
        |row| row.get(0),
    )?;
    let now = crate::kernel::clock::now_millis();
    let asked_in = super::session::turn_of(state, coordinator);
    let mut ids: BTreeMap<String, String> = BTreeMap::new();
    for (offset, &i) in order.iter().enumerate() {
        let task = &tasks[i];
        let id = uuid::Uuid::new_v4().to_string();
        let status = if task.depends_on.is_empty() { "ready" } else { "waiting" };
        let depends: Vec<&String> = task.depends_on.iter().map(|key| &ids[key]).collect();
        let harness = &chosen[i];
        db.execute(
            "INSERT INTO _alfred_agent_tasks (id, coordinator, request_id, key, goal, cwd, mode, depends, provider, model,
               status, position, created_at, updated_at, effort, module, agent, passage, asked_in)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?13, ?14, ?15, ?16, ?17, ?18)",
            params![
                id,
                coordinator,
                request_id,
                task.key,
                task.goal,
                dirs[i].to_string_lossy(),
                task.mode.as_deref().filter(|mode| *mode != "complet" || max_mode == "complet").unwrap_or("espace-de-travail"),
                serde_json::to_string(&depends)?,
                harness.provider,
                harness.model,
                status,
                start + 1 + offset as i64,
                now,
                harness.effort,
                task.module,
                perimeter.entrusted(task).or(perimeter.agent.as_deref()),
                perimeter.passage,
                asked_in,
            ],
        )?;
        ids.insert(task.key.clone(), id);
    }
    state.emit("agent:tasks", json!({ "coordinator": coordinator }));
    state.port::<dyn crate::pill::api::Activity>().entrusted(coordinator);
    // Le départ se voit dans le fil d’Alfred : à qui, et quoi (AP-46).
    // La demande de la pastille qu’Alfred confie (AP-141). Elle ne fait jamais échouer l’envoi.
    let pill_request = args.get("request").and_then(Value::as_str);
    let mut unknown_request = false;
    if perimeter.entrusts {
        let from = crate::agents::agent_roster::agent_of(state, coordinator);
        for task in &tasks {
            let entrusted = perimeter.entrusted(task);
            // Les délégués d’un agent à fiche sont lui-même : pas de trace de mission (AP-22).
            if from != crate::agents::agent_roster::ALFRED && entrusted.is_none() {
                continue;
            }
            // Le choix d’Alfred sur une demande de la pastille apprend à l’aiguilleur (AP-91).
            if let (Some(agent), true) = (entrusted, from == crate::agents::agent_roster::ALFRED) {
                unknown_request |= !state.port::<dyn crate::ai::api::Routing>().entrusted(state, coordinator, agent, pill_request, ids.get(&task.key).map(String::as_str));
            }
            let to = entrusted.unwrap_or(crate::agents::agent_traces::WORKER);
            crate::agents::agent_traces::record(state, crate::agents::agent_traces::Kind::Mission, &from, to, &format!("« {} »\n{}", task.key, task.goal));
        }
    }
    let mut answer = json!({
        "tasks": masked(state, coordinator, tasks_of(&db, coordinator)?),
        "next": if perimeter.passage.is_some() {
            "Les tâches partent dès que leurs dépendances ont réussi. Personne ne te relancera : attends-les par `alfred task_status --wait 90`, à répéter jusqu’à leur fin, puis lis leurs rapports et finis ton tour. Elles s’arrêtent quand tu finis."
        } else {
            "Les tâches partent dès que leurs dépendances ont réussi. Termine ton tour : Alfred te relance avec le rapport de chaque tâche."
        },
    });
    if native {
        answer["hint"] = json!(crate::agents::agent_roster::WORKER_IS_NATIVE);
    }
    if unknown_request {
        answer["hint"] = json!(format!("« {} » ne désigne aucune demande de la pastille : la mission est partie quand même.", pill_request.unwrap_or_default()));
    }
    Ok(answer)
}

/// Tâches parties pendant cette exécution d’Alfred : une tâche « en cours » qui n’en est pas vient d’une exécution
/// arrêtée, et plus aucune session ne la fait avancer.
fn claimed_here() -> &'static Mutex<HashSet<String>> {
    static CLAIMED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    CLAIMED.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Interface qui ferme la session d’un délégué (rechargement : la nouvelle page ferme celles de l’ancienne). Si sa
/// tâche en est interrompue, elle reprend chez cette interface, que l’utilisateur regarde, et non dans une autre.
fn closers(state: &AppState) -> &Mutex<HashMap<String, String>> {
    &state.delegate_closers
}

/// L’interface `owner` va fermer la session de `conversation` (`session::close`).
pub fn closing(state: &AppState, conversation: &str, owner: &str) {
    if let Ok(mut closers) = closers(state).lock() {
        closers.insert(conversation.to_owned(), owner.to_owned());
    }
}

/// Interfaces qui tiennent la session de la coordinatrice ou d’un de ses délégués en cours : ses tâches partent chez
/// elles. `live_owner` rend l’interface qui a ouvert la session d’une conversation.
fn holders(db: &Connection, coordinator: &str, live_owner: &dyn Fn(&str) -> Option<String>) -> AppResult<Vec<String>> {
    let mut statement = db.prepare(
        "SELECT conversation FROM _alfred_agent_tasks WHERE coordinator = ?1 AND status = 'running' AND conversation IS NOT NULL",
    )?;
    let delegates: Vec<String> = statement.query_map([coordinator], |row| row.get(0))?.collect::<Result<_, _>>()?;
    Ok(std::iter::once(coordinator.to_owned()).chain(delegates).filter_map(|conversation| live_owner(&conversation)).collect())
}

/// Action de la coordinatrice sur un délégué, gardée dans sa tâche jusqu’à ce qu’une interface l’exécute :
/// `message` (précision à déposer dans sa conversation), `stop` (arrêter son tour), `archive` (archiver sa
/// conversation).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Action {
    kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<String>,
}

fn actions_of(db: &Connection, id: &str) -> AppResult<Vec<Action>> {
    let text: Option<String> =
        db.query_row("SELECT actions FROM _alfred_agent_tasks WHERE id = ?1", [id], |row| row.get(0)).optional()?.flatten();
    Ok(text.map(|text| serde_json::from_str(&text)).transpose()?.unwrap_or_default())
}

fn set_actions(db: &Connection, id: &str, actions: &[Action]) -> AppResult<()> {
    let text = if actions.is_empty() { None } else { Some(serde_json::to_string(actions)?) };
    db.execute("UPDATE _alfred_agent_tasks SET actions = ?2 WHERE id = ?1", params![id, text])?;
    Ok(())
}

fn push_action(db: &Connection, id: &str, action: Action) -> AppResult<()> {
    let mut actions = actions_of(db, id)?;
    actions.push(action);
    set_actions(db, id, &actions)
}

/// Tâches que l’interface `owner` doit faire avancer (`launch`) : les tâches prêtes (`start`, ou `continue` pour une
/// tâche relancée dans la conversation de son délégué), les tâches interrompues à reprendre dans la conversation de
/// leur délégué (`resume`), et celles qui ont épuisé leurs reprises, rendues en échec (`report`, avec le message à
/// déposer dans la coordinatrice). S’y ajoutent les actions de la coordinatrice (`message`, `stop`, `archive`).
/// `busy` : les tâches que cette interface fait déjà avancer ; `listening` : celles dont elle attend le tour, qui
/// peuvent recevoir une précision.
///
/// Le harnais, le modèle et l’effort sont résolus au départ (`resolved`) : une tâche relancée reprend ceux que la
/// coordinatrice a alors.
pub fn claim(state: &AppState, owner: Option<&str>, busy: &[String], listening: &[String]) -> AppResult<Vec<Value>> {
    claim_with(state, owner, busy, listening, &|conversation| super::session::owner_of(state, conversation))
}

fn claim_with(
    state: &AppState,
    owner: Option<&str>,
    busy: &[String],
    listening: &[String],
    live_owner: &dyn Fn(&str) -> Option<String>,
) -> AppResult<Vec<Value>> {
    let db = open(&state.space()?)?;
    let mut here = claimed_here().lock().map_err(|_| AppError::new("La délégation est indisponible."))?;
    // Une tâche « en cours » laissée par une exécution arrêtée d’Alfred : plus rien ne la fait avancer.
    let running: Vec<String> = {
        let mut statement = db.prepare("SELECT id FROM _alfred_agent_tasks WHERE status = 'running'")?;
        let rows = statement.query_map([], |row| row.get(0))?;
        rows.collect::<Result<_, _>>()?
    };
    for id in running.iter().filter(|id| !here.contains(*id) && !busy.contains(id)) {
        db.execute(
            "UPDATE _alfred_agent_tasks SET status = 'interrupted', summary = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, STOPPED_REASON, crate::kernel::clock::now_millis()],
        )?;
    }
    // Tâches d’un passage d’automatisation qu’aucune exécution en cours ne tient : son passage est fini (AP-25).
    let orphans: Vec<String> = {
        let mut statement = db.prepare(
            "SELECT DISTINCT coordinator FROM _alfred_agent_tasks WHERE passage IS NOT NULL AND passage_done = 0",
        )?;
        let rows = statement.query_map([], |row| row.get(0))?;
        rows.collect::<Result<_, _>>()?
    };
    let open_now = open_passages().lock().map(|open| open.clone()).unwrap_or_default();
    for coordinator in orphans.iter().filter(|coordinator| !open_now.contains(*coordinator)) {
        end_passage_tasks(&db, coordinator, ENDED_WITH_PASSAGE)?;
    }
    let mut allowed: HashMap<String, bool> = HashMap::new();
    // Une autre interface tient la coordinatrice ou un de ses délégués : ses tâches partent chez elle.
    let mut mine = |coordinator: &str| {
        *allowed.entry(coordinator.to_owned()).or_insert_with(|| {
            let holders = holders(&db, coordinator, live_owner).unwrap_or_default();
            holders.is_empty() || owner.is_some_and(|owner| holders.iter().any(|holder| holder == owner))
        })
    };
    let mut claimed = Vec::new();

    // Actions de la coordinatrice. Arrêt et archivage partent chez l’interface qui tient la session du délégué ;
    // une précision, chez celle qui attend son tour. Une précision arrivée après le rapport relance le délégué dans
    // sa conversation ; celle d’une tâche interrompue part avec sa reprise.
    let with_actions: Vec<(String, String, String, Option<String>)> = {
        let mut statement = db.prepare(
            "SELECT id, coordinator, status, conversation FROM _alfred_agent_tasks WHERE actions IS NOT NULL
             ORDER BY coordinator, position",
        )?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?;
        rows.collect::<Result<_, _>>()?
    };
    for (id, coordinator, status, conversation) in with_actions {
        let Some(conversation) = conversation else {
            set_actions(&db, &id, &[])?;
            continue;
        };
        let thread: bool = db.query_row("SELECT in_thread FROM _alfred_agent_tasks WHERE id = ?1", [&id], |row| row.get(0))?;
        let held_here = busy.contains(&id)
            || match live_owner(&conversation) {
                Some(holder) => Some(holder.as_str()) == owner,
                None => mine(&coordinator),
            };
        let mut kept = Vec::new();
        let mut delivered = Vec::new();
        let mut late = Vec::new();
        for action in actions_of(&db, &id)? {
            match (action.kind.as_str(), action.text.clone()) {
                ("stop" | "archive", _) if held_here => claimed.push(json!({
                    "id": id, "coordinator": coordinator, "conversation": conversation, "launch": action.kind, "thread": thread,
                })),
                ("message", Some(text)) if status == "running" && listening.contains(&id) => delivered.push(text),
                ("message", Some(text)) if STATUSES.contains(&status.as_str()) => late.push(text),
                ("message", Some(_)) if status == "running" || status == "interrupted" => kept.push(action),
                ("stop" | "archive", _) => kept.push(action),
                _ => {}
            }
        }
        if !delivered.is_empty() {
            claimed.push(json!({
                "id": id, "coordinator": coordinator, "conversation": conversation, "launch": "message", "thread": thread,
                "message": delivered.join("\n\n"),
            }));
        }
        if !late.is_empty() {
            db.execute(
                "UPDATE _alfred_agent_tasks SET status = 'ready', resumes = 0, updated_at = ?3,
                   instruction = CASE WHEN instruction IS NULL THEN ?2 ELSE instruction || char(10) || char(10) || ?2 END
                 WHERE id = ?1",
                params![id, late.join("\n\n"), crate::kernel::clock::now_millis()],
            )?;
        }
        set_actions(&db, &id, &kept)?;
    }

    let mut statement = db.prepare(&format!(
        "SELECT {TASK_COLUMNS}, resumes, instruction FROM _alfred_agent_tasks WHERE status IN ('ready', 'interrupted')
         ORDER BY coordinator, position"
    ))?;
    let pending: Vec<(Value, i64, Option<String>)> = statement
        .query_map([], |row| Ok((task_row(row)?, row.get::<_, Option<i64>>(19)?.unwrap_or(0), row.get(20)?)))?
        .collect::<Result<_, _>>()?;
    let mut harnesses: HashMap<String, Option<Harness>> = HashMap::new();
    for (mut task, resumes, instruction) in pending {
        let id = task["id"].as_str().unwrap_or_default().to_owned();
        if busy.contains(&id) {
            // Un fil change de session entre deux tours (AP-15) : sa mission, que l’interface suit, continue.
            if task["thread"] == true && task["status"] == "interrupted" {
                db.execute("UPDATE _alfred_agent_tasks SET status = 'running', summary = NULL WHERE id = ?1", [&id])?;
            }
            continue;
        }
        let coordinator = task["coordinator"].as_str().unwrap_or_default().to_owned();
        if !mine(&coordinator) {
            continue;
        }
        let resume = task["status"] == "interrupted";
        // Prête avec une conversation : relancée dans la conversation de son délégué.
        let continued = !resume && !task["conversation"].is_null();
        // Interrompue par la fermeture qu’une interface a demandée : elle reprend chez celle-ci.
        if resume {
            let conversation = task["conversation"].as_str().unwrap_or_default();
            let closer = closers(state).lock().ok().and_then(|closers| closers.get(conversation).cloned());
            if closer.is_some_and(|closer| Some(closer.as_str()) != owner) {
                continue;
            }
            if let Ok(mut closers) = closers(state).lock() {
                closers.remove(conversation);
            }
        }
        if resume && (resumes >= MAX_RESUMES || task["conversation"].is_null()) {
            let reason = task["summary"].as_str().unwrap_or(CLOSED_REASON).to_owned();
            let summary =
                format!("{reason} Pas de nouvelle reprise automatique après {resumes} reprises : `relaunch_task` la relance.");
            let reported = report(state, &id, &json!({ "status": "failed", "summary": summary }), "")?;
            if !reported["message"].is_null() {
                claimed.push(json!({ "id": id, "coordinator": coordinator, "launch": "report", "message": reported["message"] }));
            }
            continue;
        }
        let known = harnesses.entry(coordinator.clone()).or_insert_with(|| coordinator_harness(state, &db, &coordinator));
        let given = |key: &str| task[key].as_str().map(str::to_owned);
        let asked = Harness { provider: given("provider"), model: given("model"), effort: given("effort") };
        // Tâche portée par un module : son harnais, tel quel (le modèle par défaut du CLI compris). Un module devenu
        // secret sans modèle secret entre-temps : la tâche rend un échec, sans partir.
        let module = task["module"].as_str().map(str::to_owned);
        let own = match module.as_deref().map(|module| module_task_harness(state, module)) {
            Some(Err(error)) => {
                db.execute("UPDATE _alfred_agent_tasks SET status = 'running', updated_at = ?2 WHERE id = ?1", params![id, crate::kernel::clock::now_millis()])?;
                let reported = report(state, &id, &json!({ "status": "failed", "summary": error.message }), "")?;
                if !reported["message"].is_null() {
                    claimed.push(json!({ "id": id, "coordinator": coordinator, "launch": "report", "message": reported["message"] }));
                }
                continue;
            }
            Some(Ok(own)) => own,
            None => None,
        };
        let (harness, inherited) = match own {
            Some(own) => (own, true),
            None => resolved(&asked, known.as_ref()),
        };
        // Coordinatrice passée sur un modèle secret depuis le lot : le délégué public ne part pas (AP-22).
        if let Some(refused) = known.as_ref().and_then(|known| public_after_secret(state, known, &harness)) {
            db.execute("UPDATE _alfred_agent_tasks SET status = 'running', updated_at = ?2 WHERE id = ?1", params![id, crate::kernel::clock::now_millis()])?;
            let reported = report(state, &id, &json!({ "status": "failed", "summary": format!("La tâche ne part pas : {refused}") }), "")?;
            if !reported["message"].is_null() {
                claimed.push(json!({ "id": id, "coordinator": coordinator, "launch": "report", "message": reported["message"] }));
            }
            continue;
        }
        // L’agent qui mène la tâche ne peut plus travailler (fiche retirée, illisible) : le délégué ne part pas, plutôt
        // que de partir sans sa fiche.
        if let Some(Err(error)) = task["agent"].as_str().map(|agent| crate::agents::agent_roster::usable(state, agent)) {
            db.execute("UPDATE _alfred_agent_tasks SET status = 'running', updated_at = ?2 WHERE id = ?1", params![id, crate::kernel::clock::now_millis()])?;
            let reported = report(state, &id, &json!({ "status": "failed", "summary": error.message }), "")?;
            if !reported["message"].is_null() {
                claimed.push(json!({ "id": id, "coordinator": coordinator, "launch": "report", "message": reported["message"] }));
            }
            continue;
        }
        // Une reprise emporte les précisions que la coordinatrice a données pendant l’interruption.
        let extra: Vec<String> = if resume {
            let (texts, others): (Vec<Action>, Vec<Action>) =
                actions_of(&db, &id)?.into_iter().partition(|action| action.kind == "message");
            set_actions(&db, &id, &others)?;
            texts.into_iter().filter_map(|action| action.text).collect()
        } else {
            Vec::new()
        };
        db.execute(
            "UPDATE _alfred_agent_tasks SET status = 'running', resumes = resumes + ?3, instruction = NULL, updated_at = ?2
             WHERE id = ?1",
            params![id, crate::kernel::clock::now_millis(), i64::from(resume)],
        )?;
        here.insert(id);
        task["provider"] = json!(harness.provider);
        task["model"] = json!(harness.model);
        task["effort"] = json!(harness.effort);
        task["inherited"] = json!(inherited);
        if let Some(module) = &module {
            task["moduleName"] = json!(module_name(state, module));
            task["secret"] = json!(state.port::<dyn crate::ai::api::Secrecy>().module_secret(state, module));
        }
        task["status"] = json!("running");
        // Une mission déjà partie garde sa conversation ; une mission neuve va dans le fil de son agent (AP-46).
        if task["conversation"].is_null() {
            task["thread"] = json!(goes_to_thread(state, &task));
        }
        if task["thread"] == true {
            let agent = task["agent"].as_str().unwrap_or_default().to_owned();
            task["agentName"] = json!(agent_name(state, &agent));
            let from = crate::agents::agent_roster::agent_of(state, &coordinator);
            let from = if from == crate::agents::agent_roster::ALFRED { "Alfred".to_owned() } else { agent_name(state, &from) };
            task["rules"] = json!(crate::agents::agent_roster::mission_rules(&agent, &from));
        }
        let asked = autonomy_of(task["mode"].as_str().unwrap_or_default());
        // Même mode que sa coordinatrice (AP-68) ; un module garde le sien.
        let inherited = if module.is_none() { inherited_autonomy(state, &coordinator) } else { None };
        let own = task["agent"].as_str().is_some_and(|agent| crate::agents::agent_roster::agent_of(state, &coordinator) == agent);
        // La fiche de l’agent visé dit son mode (AP-100) ; un worker de l’agent garde celui de la conversation qui le lance.
        let card = task["agent"].as_str().filter(|_| !own && module.is_none()).and_then(|agent| crate::agents::agent_roster::card_autonomy(state, agent));
        task["autonomy"] = json!(match inherited {
            _ if card.is_some() => card.as_deref().unwrap_or_default(),
            // « complet », déjà borné par celui de la coordinatrice au moment du lot, sauf pour l’agent à fiche.
            Some(_) if asked == "auto" && !own => asked,
            Some(inherited) => inherited,
            None => asked,
        });
        task["launch"] = json!(if resume {
            "resume"
        } else if continued {
            "continue"
        } else {
            "start"
        });
        if continued {
            task["message"] = json!(instruction);
        } else if !extra.is_empty() {
            task["message"] = json!(extra.join("\n\n"));
        }
        claimed.push(task);
    }
    Ok(claimed)
}

/// La session d’un délégué s’est fermée : si sa tâche était en cours, elle n’aura pas de rapport. Elle passe
/// « interrompue », avec la raison, et l’interface qui tient la coordinatrice la reprend (`claim`).
pub fn session_closed(state: &AppState, conversation: &str) {
    let closer = closers(state).lock().ok().and_then(|mut closers| closers.remove(conversation));
    let Some(db) = state.try_space().and_then(|space| open(&space).ok()) else {
        return;
    };
    let coordinator: Option<String> = db
        .query_row(
            "SELECT coordinator FROM _alfred_agent_tasks WHERE conversation = ?1 AND status = 'running'",
            [conversation],
            |row| row.get(0),
        )
        .optional()
        .ok()
        .flatten();
    let Some(coordinator) = coordinator else {
        return;
    };
    let changed = db
        .execute(
            "UPDATE _alfred_agent_tasks SET status = 'interrupted', summary = ?2, updated_at = ?3
             WHERE conversation = ?1 AND status = 'running'",
            params![conversation, CLOSED_REASON, crate::kernel::clock::now_millis()],
        )
        .unwrap_or(0);
    if changed > 0 {
        if let (Some(closer), Ok(mut closers)) = (closer, closers(state).lock()) {
            closers.insert(conversation.to_owned(), closer);
        }
        state.emit("agent:tasks", json!({ "coordinator": coordinator }));
    }
}

fn agent_name(state: &AppState, agent: &str) -> String {
    crate::agents::agent_roster::find(state, agent).ok().flatten().map_or_else(|| agent.to_owned(), |found| found.definition.name)
}

/// La mission part dans le fil de son agent (AP-46). Le fil garde ses droits et son harnais (`harness`) : une
/// coordinatrice sur un modèle secret n’y confie rien s’il est public.
fn attach_thread(state: &AppState, id: &str, conversation: &str, harness: &Harness) -> AppResult<()> {
    let db = open(&state.space()?)?;
    let (coordinator, agent): (String, Option<String>) = db
        .query_row("SELECT coordinator, agent FROM _alfred_agent_tasks WHERE id = ?1", [id], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?
        .ok_or_else(|| AppError::new("Cette tâche n’existe pas."))?;
    let agent = agent.ok_or_else(|| AppError::new("Cette tâche n’a pas d’agent : elle n’a pas de fil."))?;
    if crate::kernel::conversation_scope::scope_of(state, conversation).is_some() || is_delegate(&db, conversation)? {
        return Err(AppError::new("Cette conversation n’est pas le fil d’un agent."));
    }
    if let Some(refused) = coordinator_harness(state, &db, &coordinator).and_then(|known| public_after_secret(state, &known, harness)) {
        return Err(AppError::new(format!("La tâche ne part pas : {refused}")));
    }
    crate::agents::agent_roster::bind_delegate(state, conversation, &agent)?;
    db.execute("UPDATE _alfred_agent_tasks SET conversation = ?2, in_thread = 1 WHERE id = ?1", params![id, conversation])?;
    Ok(())
}

/// La conversation du délégué est créée : elle hérite du périmètre de la coordinatrice (module, fonctions, entrées
/// imposées), si bien que la confidentialité d’un agent de page vaut pour toute la chaîne.
pub fn attach(state: &AppState, id: &str, conversation: &str) -> AppResult<()> {
    let db = open(&state.space()?)?;
    let (coordinator, module, agent): (String, Option<String>, Option<String>) = db
        .query_row("SELECT coordinator, module, agent FROM _alfred_agent_tasks WHERE id = ?1", [id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .optional()?
        .ok_or_else(|| AppError::new("Cette tâche n’existe pas."))?;
    // L’agent qui mène la tâche tient la conversation dès maintenant, par le cœur (AP-22) : sa fiche borne le délégué
    // (skills, dossiers, capacités, permissions) même si la coquille ne l’a pas encore rattachée.
    if let Some(agent) = &agent {
        crate::agents::agent_roster::bind_delegate(state, conversation, agent)?;
    }
    db.execute("UPDATE _alfred_agent_tasks SET conversation = ?2, in_thread = 0 WHERE id = ?1", params![id, conversation])?;
    let app = state.app_db()?;
    // Tâche portée par un module : le délégué n’atteint que lui (le périmètre de la coordinatrice, s’il est déjà tenu
    // à ce module) ; sa session s’ouvre sur le modèle du module, vérifié par `agents.start`.
    let scope = match (module, app_db::agent_scope(&app, &coordinator)?) {
        (Some(module), Some(scope)) if scope.module == module => Some(scope),
        (Some(module), _) => Some(AgentScope { module, ..AgentScope::default() }),
        (None, scope) => scope,
    };
    if let Some(scope) = scope {
        app_db::set_agent_scope(&app, conversation, &scope)?;
    }
    Ok(())
}

/// Contrat de retour d’un délégué, vérifié : statut connu, résumé borné, livrables relatifs et présents dans son
/// dossier.
fn checked_contract(cwd: &Path, report: &Value) -> (String, String, Vec<String>, Vec<String>) {
    let status = report["status"].as_str().filter(|status| STATUSES.contains(status)).unwrap_or("failed").to_owned();
    let summary: String = report["summary"]
        .as_str()
        .unwrap_or("Le délégué n’a pas rendu de résumé.")
        .chars()
        .take(SUMMARY_CHARS)
        .collect();
    let artifacts = report["artifacts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|path| crate::accounts::api::resolve(cwd, path).is_ok_and(|full| full.exists()))
        .map(str::to_owned)
        .take(100)
        .collect();
    let questions = report["questions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|question| question.chars().take(1000).collect())
        .take(20)
        .collect();
    (status, summary, artifacts, questions)
}

/// La réponse d’un délégué sans le bloc de contrat qui la finit, bornée ; vide : elle ne dit que le contrat. Rend aussi
/// s’il en reste à lire.
fn answer_of(full: &str) -> (String, bool) {
    let text = full.trim();
    let block = ["```alfred-report", "```json"].iter().filter_map(|fence| text.rfind(fence)).max();
    let answer = match block {
        Some(start) if text[start + 3..].trim_end().strip_suffix("```").is_some_and(|inside| !inside.contains("```") && inside.contains("\"status\"")) => text[..start].trim_end(),
        _ => text,
    };
    match answer.char_indices().nth(ANSWER_CHARS) {
        Some((end, _)) => (answer[..end].to_string(), true),
        None => (answer.to_string(), false),
    }
}

/// Le tour qui a confié cette tâche (AP-182).
pub(crate) fn asked_in(state: &AppState, id: &str) -> Option<String> {
    let db = open(&state.space().ok()?).ok()?;
    db.query_row("SELECT asked_in FROM _alfred_agent_tasks WHERE id = ?1", [id], |row| row.get(0)).ok().flatten()
}

/// Le titre d’une tâche.
pub fn key_of(state: &AppState, id: &str) -> Option<String> {
    let db = open(&state.space().ok()?).ok()?;
    db.query_row("SELECT key FROM _alfred_agent_tasks WHERE id = ?1", [id], |row| row.get(0)).ok()
}

/// Un délégué a fini son tour : son contrat est gardé, ses dépendants partent ou sont annulés. Rend le message à
/// déposer dans la coordinatrice. Une tâche qui ne travaille plus (arrêtée par la coordinatrice, ou avec elle) garde
/// son statut : le rapport est ignoré (`ignored`) et la coordinatrice n’est pas relancée.
pub fn report(state: &AppState, id: &str, contract: &Value, full: &str) -> AppResult<Value> {
    let db = open(&state.space()?)?;
    type Row = (String, String, String, String, Option<String>, Option<String>, Option<String>, i64);
    let (coordinator, key, cwd, current, module, agent, passage, since): Row = db
        .query_row("SELECT coordinator, key, cwd, status, module, agent, passage, created_at FROM _alfred_agent_tasks WHERE id = ?1", [id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?, row.get(6)?, row.get(7)?))
        })
        .optional()?
        .ok_or_else(|| AppError::new("Cette tâche n’existe pas."))?;
    let conversation: Option<String> = db.query_row(
        "SELECT conversation FROM _alfred_agent_tasks WHERE id = ?1 AND in_thread = 0",
        [id],
        |row| row.get(0),
    ).optional()?.flatten();
    // Ce que ce délégué a confié finit avec lui : plus personne n’en lirait le rapport.
    if let Some(conversation) = &conversation {
        delegate_ended(state, &db, conversation)?;
    }
    if current != "running" && current != "interrupted" {
        return Ok(json!({ "coordinator": coordinator, "ignored": true, "status": current }));
    }
    let root = Path::new(&cwd).canonicalize().unwrap_or_else(|_| PathBuf::from(&cwd));
    let (status, summary, artifacts, questions) = checked_contract(&root, contract);
    db.execute(
        "UPDATE _alfred_agent_tasks SET status = ?2, summary = ?3, report = ?4, artifacts = ?5, questions = ?6, updated_at = ?7
         WHERE id = ?1",
        params![id, status, summary, full, serde_json::to_string(&artifacts)?, serde_json::to_string(&questions)?, crate::kernel::clock::now_millis()],
    )?;
    settle_dependents(&db, &coordinator)?;
    state.emit("agent:tasks", json!({ "coordinator": coordinator }));
    // Module secret et coordinatrice sur un modèle public : le statut seul, le résultat reste chez le délégué.
    let kept = kept_result(state, &coordinator, module.as_deref());
    let mut message = format!("Rapport de la tâche déléguée « {key} » : {status}.\n\n{}", kept.as_deref().unwrap_or(&summary));
    // Compte rendu d’une mission confiée à un autre agent (AP-8), par Alfred ou par un agent : une ligne repliée dans
    // le fil de qui l’a confiée (AP-16). Le délégué d’un agent à fiche (lui-même, AP-22) n’en laisse pas.
    let from = crate::agents::agent_roster::agent_of(state, &coordinator);
    if let Some(agent) = agent.as_deref().filter(|agent| *agent != crate::agents::agent_roster::ALFRED && **agent != from) {
        let text = format!("« {key} » : {status}.\n{}", kept.as_deref().unwrap_or(&summary));
        crate::agents::agent_traces::record(state, crate::agents::agent_traces::Kind::MissionReport, agent, &from, &text);
    }
    // La réponse entière part avec le rapport (AP-54) : sans elle, la coordinatrice ne saurait dire que « c’est fait ».
    let (answer, cut) = answer_of(full);
    let answered = kept.is_none() && !answer.is_empty() && answer != summary;
    if answered {
        message.push_str(&format!("\n\nRéponse entière du délégué :\n<reponse>\n{answer}\n</reponse>"));
        if cut {
            message.push_str(&format!("\nLa suite se lit avec `read_report` (identifiant {id})."));
        }
    }
    if !artifacts.is_empty() && kept.is_none() {
        message.push_str(&format!("\n\nLivrables (dans {cwd}) : {}", artifacts.join(", ")));
    }
    if !questions.is_empty() && kept.is_none() {
        message.push_str(&format!("\n\nQuestions :\n- {}", questions.join("\n- ")));
    }
    let remaining: i64 = db.query_row(
        "SELECT count(*) FROM _alfred_agent_tasks WHERE coordinator = ?1 AND status IN ('waiting', 'ready', 'running', 'interrupted')",
        [&coordinator],
        |row| row.get(0),
    )?;
    message.push_str(&format!("\n\nTâches encore en cours ou en attente : {remaining}."));
    if kept.is_none() && !answered && !full.trim().is_empty() {
        message.push_str(&format!(" `read_report` lit le rapport complet (identifiant {id})."));
    }
    if answered && remaining == 0 {
        message.push_str("\n\nRéponds maintenant à la demande de l’utilisateur, avec le contenu lui-même : s’il a demandé une liste, donne toute la liste. Ne dis pas seulement que c’est fait et ne renvoie pas au fil de l’agent. Si la demande est vocale, marque ta phrase à dire `<say>…</say>`.");
    }
    // Passage d’automatisation (AP-25) ou délégué : il attend ses tâches dans son tour (`task_status` avec `wait`) ;
    // un message le relancerait après sa fin.
    if passage.is_some() {
        return Ok(json!({ "coordinator": coordinator, "status": status }));
    }
    // `since` : la coquille retrouve la demande qui a confié la tâche, dite ou écrite (AP-134).
    Ok(json!({ "coordinator": coordinator, "message": message, "status": status, "since": since }))
}

/// Une mission déjà rendue a une suite (retour d’un sous-agent ou d’une commande de fond, suivi perdu, AP-151) : le
/// message à déposer dans la coordinatrice, avec ce qu’un module secret n’y laisse pas entrer.
pub fn follow_up(state: &AppState, id: &str, text: &str) -> AppResult<Value> {
    let db = open(&state.space()?)?;
    let (coordinator, key, module, since): (String, String, Option<String>, i64) = db
        .query_row("SELECT coordinator, key, module, created_at FROM _alfred_agent_tasks WHERE id = ?1", [id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .optional()?
        .ok_or_else(|| AppError::new("Cette tâche n’existe pas."))?;
    let answer = match kept_result(state, &coordinator, module.as_deref()) {
        Some(kept) => kept,
        None => format!("<reponse>\n{}\n</reponse>", answer_of(text).0),
    };
    let message = format!(
        "Suite de la mission « {key} », après son premier rapport :\n\n{answer}\n\nDis à l’utilisateur ce qui est nouveau, avec le contenu lui-même. Si la demande est vocale, marque ta phrase à dire `<say>…</say>`."
    );
    Ok(json!({ "coordinator": coordinator, "message": message, "since": since }))
}

/// Les tâches en attente d’une coordinatrice : prêtes quand toutes leurs dépendances ont réussi, annulées dès que
/// l’une a fini sans succès. Rend les clés des tâches annulées.
fn settle_dependents(db: &Connection, coordinator: &str) -> AppResult<Vec<String>> {
    let mut cancelled = Vec::new();
    let waiting: Vec<(String, String, String)> = {
        let mut statement =
            db.prepare("SELECT id, depends, key FROM _alfred_agent_tasks WHERE coordinator = ?1 AND status = 'waiting'")?;
        let rows = statement.query_map([coordinator], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        rows.collect::<Result<_, _>>()?
    };
    let status_of = |task: &str| -> AppResult<String> {
        Ok(db.query_row("SELECT status FROM _alfred_agent_tasks WHERE id = ?1", [task], |row| row.get(0))?)
    };
    let mut cascade = true;
    while cascade {
        cascade = false;
        for (task, depends, key) in &waiting {
            if status_of(task)? != "waiting" {
                continue;
            }
            // Des dépendances illisibles ne valent pas « aucune » : la tâche partirait avant celles qu’elle attend.
            let depends: Vec<String> = serde_json::from_str(depends)?;
            let statuses: Vec<String> = depends.iter().map(|dependency| status_of(dependency)).collect::<AppResult<_>>()?;
            if statuses.iter().all(|status| status == "success") {
                db.execute("UPDATE _alfred_agent_tasks SET status = 'ready' WHERE id = ?1", [task])?;
            } else if statuses.iter().any(|status| STATUSES.contains(&status.as_str()) && status != "success") {
                db.execute(
                    "UPDATE _alfred_agent_tasks SET status = 'cancelled', summary = 'Annulée : une tâche dont elle dépend n’a pas réussi.' WHERE id = ?1",
                    [task],
                )?;
                cancelled.push(key.clone());
                cascade = true;
            }
        }
    }
    Ok(cancelled)
}

/// Rapport complet d’une tâche, par pages de 4 000 caractères.
pub fn read_report(state: &AppState, coordinator: &str, id: &str, page: usize) -> AppResult<Value> {
    let db = open(&state.space()?)?;
    let (report, module): (Option<String>, Option<String>) = db
        .query_row(
            "SELECT report, module FROM _alfred_agent_tasks WHERE id = ?1 AND coordinator = ?2",
            params![id, coordinator],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
        .ok_or_else(|| AppError::new("Cette tâche n’appartient pas à cette conversation."))?;
    if let (Some(module), Some(_)) = (&module, kept_result(state, coordinator, module.as_deref())) {
        return Err(crate::ai::api::refused(
            module,
            crate::kernel::i18n::fr("cette conversation tourne sur un modèle public, son rapport reste dans la conversation du délégué."),
        ));
    }
    let text: Vec<char> = report.unwrap_or_default().chars().collect();
    let pages = text.len().div_ceil(REPORT_PAGE).max(1);
    let start = page.min(pages - 1) * REPORT_PAGE;
    Ok(json!({
        "page": page.min(pages - 1),
        "pages": pages,
        "text": text[start..(start + REPORT_PAGE).min(text.len())].iter().collect::<String>(),
    }))
}

/// Statut, conversation et archivage d’une tâche de la coordinatrice ; une autre coordinatrice n’y touche pas.
fn owned_task(state: &AppState, db: &Connection, coordinator: &str, id: &str) -> AppResult<(String, Option<String>, bool)> {
    let (status, conversation, archived): (String, Option<String>, i64) = db
        .query_row(
            "SELECT status, conversation, archived FROM _alfred_agent_tasks WHERE id = ?1 AND coordinator = ?2",
            params![id, coordinator],
            |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, Option<i64>>(2)?.unwrap_or(0))),
        )
        .optional()?
        .ok_or_else(|| AppError::new("Cette tâche n’appartient pas à cette conversation."))?;
    let archived = archived != 0 || conversation.as_deref().is_some_and(|conversation| conversation_archived(state, conversation));
    Ok((status, conversation, archived))
}

/// La conversation a-t-elle été archivée (par l’utilisateur ou par la coordinatrice) ?
fn conversation_archived(state: &AppState, conversation: &str) -> bool {
    state.app_db.lock().ok().is_some_and(|db| {
        db.query_row("SELECT json_extract(data, '$.archived') FROM conversations WHERE id = ?1", [conversation], |row| {
            row.get::<_, Option<i64>>(0)
        })
        .optional()
        .ok()
        .flatten()
        .flatten()
        .is_some_and(|archived| archived != 0)
    })
}

/// Précision de la coordinatrice, ajoutée à l’objectif gardé de la tâche.
fn precision(text: &str) -> String {
    format!("Précision de la coordinatrice : {text}")
}

/// Question de la coordinatrice : le délégué y répond toujours, dans son rapport. Sans cette consigne, il appliquait
/// la question comme une précision, sans réponse, et la coordinatrice la reposait en boucle.
fn question(text: &str) -> String {
    format!("Question de la coordinatrice : {text}\nRéponds-y dans le `summary` de ton rapport, même si ta tâche est déjà faite.")
}

const WAIT_FOR_IT: &str = "Personne ne te relancera : attends la tâche par `alfred task_status --wait 90`, à répéter jusqu’à sa fin.";

/// Cette coordinatrice attend-elle ses tâches dans son tour (passage d’automatisation, délégué) ?
fn waits(state: &AppState, conversation: &str) -> bool {
    passage_of(crate::kernel::conversation_scope::scope_of(state, conversation).as_ref()).is_some() || is_delegate_conversation(state, conversation)
}

fn checked_instruction(text: Option<&str>) -> AppResult<Option<&str>> {
    match text.map(str::trim) {
        Some("") | None => Ok(None),
        Some(text) if text.len() > 20_000 => Err(AppError::new("La consigne est trop longue.")),
        Some(text) => Ok(Some(text)),
    }
}

/// Relance une tâche qui ne travaille plus (finie, réussie ou non, arrêtée ou interrompue), avec une consigne
/// facultative, ajoutée à son objectif. Par défaut, le délégué reprend dans sa conversation : il garde son contexte et
/// sa session de CLI, et reçoit la consigne. `fresh` (ou une tâche jamais partie) la relance dans une conversation
/// neuve, avec l’objectif complet. Une conversation archivée ne se reprend pas : l’archivage est une décision de
/// l’utilisateur ou de la coordinatrice, qu’un agent ne défait pas en silence ; `fresh` reste possible.
/// Elle repart avec le harnais que la coordinatrice a au moment de la relance, sauf ce que la tâche précise (`claim`).
pub fn relaunch(state: &AppState, coordinator: &str, id: &str, extra: Option<&str>, fresh: bool) -> AppResult<Value> {
    let db = open(&state.space()?)?;
    let extra = checked_instruction(extra)?;
    let (status, conversation, archived) = owned_task(state, &db, coordinator, id)?;
    if WORKING.contains(&status.as_str()) && status != "interrupted" {
        return Err(AppError::new(
            "Cette tâche travaille encore (ou attend de partir) : complète-la avec `add_to_task`, ou arrête-la avec `stop_task`.",
        ));
    }
    let in_place = !fresh && conversation.is_some();
    let thread: bool = db.query_row("SELECT in_thread FROM _alfred_agent_tasks WHERE id = ?1", [id], |row| row.get(0))?;
    if in_place && archived {
        return Err(AppError::new(
            "La conversation de ce délégué est archivée : relance la tâche avec `fresh: true`, dans une conversation neuve.",
        ));
    }
    let messages: Vec<Action> = actions_of(&db, id)?.into_iter().filter(|action| action.kind != "message").collect();
    set_actions(&db, id, &messages)?;
    db.execute(
        "UPDATE _alfred_agent_tasks SET status = 'ready', resumes = 0, updated_at = ?5,
           conversation = CASE WHEN ?4 THEN conversation ELSE NULL END,
           archived = CASE WHEN ?4 THEN archived ELSE 0 END,
           instruction = CASE WHEN ?4 THEN ?3 ELSE NULL END,
           goal = CASE WHEN ?3 IS NULL THEN goal ELSE goal || char(10) || char(10) || 'Précision de la coordinatrice : ' || ?3 END
         WHERE id = ?1 AND coordinator = ?2",
        params![id, coordinator, extra, in_place, crate::kernel::clock::now_millis()],
    )?;
    // Elle suit désormais le tour qui la relance (AP-182).
    state.port::<dyn crate::pill::api::Exchanges>().mission_asked_again(state, coordinator, id);
    state.emit("agent:tasks", json!({ "coordinator": coordinator }));
    state.port::<dyn crate::pill::api::Activity>().entrusted(coordinator);
    Ok(json!({
        "relaunched": id,
        "conversation": if in_place || thread { "same" } else { "new" },
        "next": if waits(state, coordinator) { WAIT_FOR_IT } else { "Termine ton tour : Alfred te relance avec le rapport de la tâche." },
    }))
}

/// Complète la tâche d’un délégué : la précision rejoint son objectif. S’il travaille, elle part aussi dans sa
/// conversation (glissée dans sa réponse si son agent le sait, sinon à la suite) ; la tâche reste en cours et rend un
/// seul rapport. Une tâche pas encore partie la reçoit avec son objectif. Une tâche finie se relance.
/// `asked` en fait une question : le délégué y répond dans son rapport. Elle ne change pas l’objectif d’un délégué
/// au travail : une relance `fresh` ne la reposerait pas.
pub fn add_to_task(state: &AppState, coordinator: &str, id: &str, text: &str, asked: bool) -> AppResult<Value> {
    let db = open(&state.space()?)?;
    let text = checked_instruction(Some(text))?.ok_or_else(|| AppError::new("La précision est vide."))?;
    let (status, conversation, _) = owned_task(state, &db, coordinator, id)?;
    if !WORKING.contains(&status.as_str()) {
        return Err(AppError::new(
            "Cette tâche est finie : relance-la avec `relaunch_task` et ta consigne (`instruction`).",
        ));
    }
    let live = conversation.is_some() && (status == "running" || status == "interrupted");
    let message = if asked { question(text) } else { precision(text) };
    if !(asked && live) {
        db.execute(
            "UPDATE _alfred_agent_tasks SET goal = goal || char(10) || char(10) || ?3, updated_at = ?4
             WHERE id = ?1 AND coordinator = ?2",
            params![id, coordinator, message, crate::kernel::clock::now_millis()],
        )?;
    }
    state.port::<dyn crate::pill::api::Exchanges>().mission_asked_again(state, coordinator, id);
    if live {
        push_action(&db, id, Action { kind: "message".into(), text: Some(message) })?;
        state.emit("agent:tasks", json!({ "coordinator": coordinator }));
    }
    Ok(json!({
        "added": id,
        "delivered": if live { "conversation" } else { "goal" },
        "next": if live {
            "La précision part dans la conversation du délégué ; sa tâche reste en cours et rend un seul rapport."
        } else {
            "La précision rejoint l’objectif : le délégué la recevra à son départ."
        },
    }))
}

/// Arrête la tâche d’un délégué qui travaille ou attend de partir : elle passe « annulée » (« Arrêtée par la
/// coordinatrice »), ses dépendants sont annulés comme après un échec, et son tour est interrompu. Le rapport de ce
/// tour annulé est ignoré (`report`) : la coordinatrice n’est pas relancée. Rend `false` si la tâche ne travaillait
/// pas (`None`), sinon les clés des dépendants annulés.
fn stop_one(db: &Connection, coordinator: &str, id: &str) -> AppResult<Option<Vec<String>>> {
    let (status, conversation, thread): (String, Option<String>, bool) = db.query_row(
        "SELECT status, conversation, in_thread FROM _alfred_agent_tasks WHERE id = ?1 AND coordinator = ?2",
        params![id, coordinator],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    if !WORKING.contains(&status.as_str()) {
        return Ok(None);
    }
    db.execute(
        "UPDATE _alfred_agent_tasks SET status = 'cancelled', summary = ?3, instruction = NULL, updated_at = ?4
         WHERE id = ?1 AND coordinator = ?2",
        params![id, coordinator, STOPPED_BY_COORDINATOR, crate::kernel::clock::now_millis()],
    )?;
    // Ses précisions en attente n’ont plus d’objet ; son tour en cours s’arrête.
    let mut actions: Vec<Action> = actions_of(db, id)?.into_iter().filter(|action| action.kind != "message").collect();
    if (status == "running" || (thread && status == "interrupted")) && conversation.is_some() {
        actions.push(Action { kind: "stop".into(), text: None });
    }
    set_actions(db, id, &actions)?;
    // Un délégué arrêté emporte ce qu’il a confié.
    if let (false, Some(conversation)) = (thread, &conversation) {
        end_passage_tasks(db, conversation, ENDED_WITH_DELEGATE)?;
    }
    Ok(Some(settle_dependents(db, coordinator)?))
}

/// Tâches en cours que mène `agent` (AP-165) : coordinatrice, identifiant, titre.
pub(crate) fn working_for(state: &AppState, agent: &str) -> AppResult<Vec<(String, String, String)>> {
    let db = open(&state.space()?)?;
    let mut statement = db.prepare("SELECT coordinator, id, key, status FROM _alfred_agent_tasks WHERE agent = ?1 ORDER BY created_at")?;
    let rows = statement.query_map([agent], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?, row.get::<_, String>(3)?))
    })?;
    let rows = rows.collect::<Result<Vec<_>, _>>()?;
    Ok(rows.into_iter().filter(|row| WORKING.contains(&row.3.as_str())).map(|row| (row.0, row.1, row.2)).collect())
}

pub fn stop_task(state: &AppState, coordinator: &str, id: &str) -> AppResult<Value> {
    let db = open(&state.space()?)?;
    owned_task(state, &db, coordinator, id)?;
    let cancelled = stop_one(&db, coordinator, id)?
        .ok_or_else(|| AppError::new("Cette tâche ne travaille pas : il n’y a rien à arrêter."))?;
    state.emit("agent:tasks", json!({ "coordinator": coordinator }));
    Ok(json!({
        "stopped": id,
        "status": "cancelled",
        "cancelledDependents": cancelled,
        "next": "La tâche est arrêtée ; aucun rapport ne suivra. `relaunch_task` la relance.",
    }))
}

/// Archive la conversation d’un délégué, après l’avoir arrêté s’il travaillait. La tâche reste lisible dans
/// `task_status` (`archived`).
pub fn archive_task(state: &AppState, coordinator: &str, id: &str) -> AppResult<Value> {
    let db = open(&state.space()?)?;
    let (_, conversation, _) = owned_task(state, &db, coordinator, id)?;
    let stopped = stop_one(&db, coordinator, id)?;
    db.execute("UPDATE _alfred_agent_tasks SET archived = 1 WHERE id = ?1", [id])?;
    // Le fil d’un agent ne s’archive jamais : seule la tâche est rangée (AP-46).
    let thread: bool = db.query_row("SELECT in_thread FROM _alfred_agent_tasks WHERE id = ?1", [id], |row| row.get(0))?;
    if conversation.is_some() && !thread {
        push_action(&db, id, Action { kind: "archive".into(), text: None })?;
    }
    state.emit("agent:tasks", json!({ "coordinator": coordinator }));
    Ok(json!({
        "archived": id,
        "stopped": stopped.is_some(),
        "cancelledDependents": stopped.unwrap_or_default(),
        "next": if thread { "La tâche est rangée ; le fil de l’agent reste ouvert. `relaunch_task` avec `fresh: true` la relance." } else { "La conversation du délégué est archivée ; la tâche reste dans `task_status`. `relaunch_task` avec `fresh: true` la relance." },
    }))
}

/// Tâches de la coordinatrice pour `task_status`, avec l’archivage des conversations de leurs délégués.
fn status_of_tasks(state: &AppState, coordinator: &str) -> AppResult<Vec<Value>> {
    let mut tasks = masked(state, coordinator, tasks_of(&open(&state.space()?)?, coordinator)?);
    for task in &mut tasks {
        if task["archived"] != true && task["conversation"].as_str().is_some_and(|conversation| conversation_archived(state, conversation)) {
            task["archived"] = json!(true);
        }
    }
    Ok(tasks)
}

/// Une précision livrée trop tard (le tour du délégué venait de finir) revient dans la tâche : `claim` la livre à
/// la reprise, ou relance le délégué dans sa conversation si la tâche est finie.
pub fn defer(state: &AppState, id: &str, text: &str) -> AppResult<()> {
    let db = open(&state.space()?)?;
    let coordinator: String = db.query_row("SELECT coordinator FROM _alfred_agent_tasks WHERE id = ?1", [id], |row| row.get(0))?;
    push_action(&db, id, Action { kind: "message".into(), text: Some(text.to_owned()) })?;
    state.emit("agent:tasks", json!({ "coordinator": coordinator }));
    Ok(())
}

/// Ce qu’un arrêt a coupé : les conversations de délégués à interrompre, et les tours à couper dans les fils (`turn` :
/// début de l’identifiant). `tasks` : toutes les tâches de la chaîne, dont un compte rendu tardif ne relance personne.
#[derive(Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stopped {
    pub running: Vec<String>,
    pub turns: Vec<StoppedTurn>,
    pub tasks: Vec<String>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct StoppedTurn {
    pub conversation: String,
    pub turn: String,
}

/// La coordinatrice est arrêtée ou archivée (AP-80) : tout ce qu’elle a confié s’arrête avec elle, et ce que ses
/// missions ont confié à leur tour. Une mission peut avoir rendu son compte rendu et laisser un délégué au travail : la
/// chaîne se suit donc aussi par les tâches finies. Ne sont pas touchés : les passages d’automatisation, et ce que
/// l’utilisateur a demandé lui-même à un agent dans son fil (AP-46).
pub fn stop(state: &AppState, coordinator: &str) -> AppResult<Stopped> {
    struct Known {
        id: String,
        coordinator: String,
        working: bool,
        running: bool,
        conversation: Option<String>,
        thread: bool,
        asked_in: Option<String>,
    }
    let mut db = open(&state.space()?)?;
    let db = db.transaction()?;
    let known: Vec<Known> = {
        let mut statement = db.prepare(
            "SELECT id, coordinator, status, conversation, in_thread, asked_in FROM _alfred_agent_tasks
             WHERE passage IS NULL OR passage LIKE 'tache:%'",
        )?;
        let rows = statement.query_map([], |row| {
            let status: String = row.get(2)?;
            Ok(Known {
                id: row.get(0)?,
                coordinator: row.get(1)?,
                working: WORKING.contains(&status.as_str()),
                running: status == "running",
                conversation: row.get(3)?,
                thread: row.get(4)?,
                asked_in: row.get(5)?,
            })
        })?;
        rows.collect::<Result<_, _>>()?
    };
    let mut stopped = Stopped::default();
    let mut chain: Vec<&Known> = known.iter().filter(|task| task.coordinator == coordinator).collect();
    let mut seen: HashSet<&str> = chain.iter().map(|task| task.id.as_str()).collect();
    while let Some(task) = chain.pop() {
        // Les tours que cette tâche a ouverts : son compte rendu chez sa coordinatrice, sa mission dans un fil.
        let mut opened = vec![StoppedTurn { conversation: task.coordinator.clone(), turn: format!("task:{}:", task.id) }];
        if let (true, Some(thread)) = (task.thread, &task.conversation) {
            opened.push(StoppedTurn { conversation: thread.clone(), turn: format!("mission-{}:", task.id) });
        }
        for next in &known {
            let asked = |turn: &StoppedTurn| {
                next.coordinator == turn.conversation && next.asked_in.as_deref().is_some_and(|id| id.starts_with(&turn.turn))
            };
            // Ce qu’un délégué a confié à son tour.
            let entrusted = !task.thread && task.conversation.as_deref() == Some(next.coordinator.as_str());
            if !seen.contains(next.id.as_str()) && (entrusted || opened.iter().any(asked)) {
                seen.insert(&next.id);
                chain.push(next);
            }
        }
        if task.working {
            stop_one(&db, &task.coordinator, &task.id)?;
        }
        if let (true, false, Some(conversation)) = (task.running, task.thread, &task.conversation) {
            stopped.running.push(conversation.clone());
        }
        stopped.turns.append(&mut opened);
        stopped.tasks.push(task.id.clone());
    }
    db.commit()?;
    state.emit("agent:tasks", json!({ "coordinator": coordinator }));
    Ok(stopped)
}

/// Délégués d’une coordinatrice et coordinatrice d’un délégué, pour la liste des conversations.
pub fn links(state: &AppState) -> AppResult<Value> {
    let db = open(&state.space()?)?;
    let mut statement = db.prepare("SELECT conversation, coordinator, key, status FROM _alfred_agent_tasks WHERE conversation IS NOT NULL AND in_thread = 0")?;
    let rows: Vec<Value> = statement
        .query_map([], |row| {
            Ok(json!({ "conversation": row.get::<_, String>(0)?, "coordinator": row.get::<_, String>(1)?,
                       "key": row.get::<_, String>(2)?, "status": row.get::<_, String>(3)? }))
        })?
        .collect::<Result<_, _>>()?;
    let mut statement = db.prepare("SELECT conversation FROM _alfred_agent_coordinators")?;
    let coordinators: Vec<String> = statement.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?;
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
    let working = WORKING.iter().map(|status| format!("'{status}'")).collect::<Vec<_>>().join(", ");
    db.query_row(
        &format!("SELECT count(*) FROM _alfred_agent_tasks WHERE coordinator = ?1 AND status IN ({working})"),
        [coordinator],
        |row| row.get(0),
    )
    .unwrap_or(0)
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
    let db = open(&state.space()?)?;
    let working = WORKING.iter().map(|status| format!("'{status}'")).collect::<Vec<_>>().join(", ");
    let query = format!(
        "SELECT coordinator, COUNT(*), SUM(CASE WHEN status IN ({working}) THEN 1 ELSE 0 END) FROM _alfred_agent_tasks AS task
         WHERE created_at >= (SELECT MIN(created_at) FROM _alfred_agent_tasks AS other
                              WHERE other.coordinator = task.coordinator AND other.status IN ({working}))
         GROUP BY coordinator ORDER BY coordinator"
    );
    let mut statement = db.prepare(&query)?;
    let rows = statement.query_map([], |row| {
        let total: i64 = row.get(1)?;
        let busy: i64 = row.get(2)?;
        Ok((row.get::<_, String>(0)?, usize::try_from(total - busy).unwrap_or(0), usize::try_from(total).unwrap_or(0)))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Les tâches déléguées en cours se voient dans la pastille (AP-10), d’après la base : une activité par coordinatrice.
fn sync_pill(state: &AppState) {
    match progress(state) {
        #[cfg(not(test))]
        Ok(working) => state.port::<dyn crate::pill::api::Activity>().delegations(state, working),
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
        state.port::<dyn crate::pill::api::Activity>().delegations(state, working);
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
