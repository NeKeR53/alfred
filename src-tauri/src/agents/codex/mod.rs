//! Codex : `codex app-server`, JSON-RPC ligne à ligne, sur les types générés depuis
//! `codex app-server generate-json-schema` (`generated.rs`, voir `src-tauri/codegen`). Les paramètres envoyés sont
//! construits puis validés par ces types ; les notifications sont lues par eux. Un message que les types ne
//! reconnaissent pas (CLI plus récent) est ignoré sans faire échouer la session.

#[rustfmt::skip]
#[allow(clippy::all)]
mod generated;
mod shared;

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use generated as g;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::oneshot;

use super::content::{content_files, image_data_url, is_document, pretty, readable};
use super::event::{
    with_reason, ActionType, Activity, ActivityAction, ActivityKind, ActivityStatus, ApprovalOption, ApprovalRequest,
    AgentTask, DeliveryState, HarnessEvent, OptionKind, PlanStatus, PlanStep, SessionStatus, TaskKind, TaskStatus,
};
use super::adapters::process::{unavailable, LineProcess};
use super::adapters::{app_runtime, codex_files, folders};
use super::session::{attached_list, message_text, Autonomy, InputFile, Launch, Model, Sink, StartOptions};
use super::command;
use crate::kernel::error::{arg, AppError, AppResult};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const CLIENT: (&str, &str) = ("alfred", "Alfred");

fn protocol_error(action: &str) -> AppError {
    AppError::new(format!("Codex CLI n’a pas pu {action}. Fermez la conversation puis réessayez."))
}

/// Valeur typée par le protocole généré : les paramètres envoyés en sont validés.
fn typed<T: DeserializeOwned + Serialize>(value: Value) -> AppResult<Value> {
    let typed: T = serde_json::from_value(value).map_err(|error| {
        log::warn!("paramètres Codex refusés par les types du protocole : {error}");
        protocol_error("préparer la requête")
    })?;
    serde_json::to_value(typed).map_err(|_| protocol_error("préparer la requête"))
}

/// Lecture typée d’un message entrant ; `None` si le CLI a dérivé du schéma vendu.
fn read<T: DeserializeOwned>(value: &Value) -> Option<T> {
    serde_json::from_value(value.clone()).ok()
}

/// Erreur annoncée par Codex (`error`), lue dans le JSON brut : chaque version de Codex y ajoute des champs
/// (`codexErrorInfo`, `misalignment`…) que le type généré refusait, et l’échec se perdait.
struct ErrorNotice {
    message: String,
    turn: String,
    will_retry: bool,
}

fn error_notice(params: &Value) -> Option<ErrorNotice> {
    let message = params["error"]["message"].as_str().or(params["message"].as_str())?.trim().to_owned();
    Some(ErrorNotice {
        message,
        turn: params["turnId"].as_str().unwrap_or_default().to_owned(),
        will_retry: params["willRetry"].as_bool().unwrap_or(false),
    })
}

/// Fin de tour (`turn/completed`) lue dans le JSON brut : son identifiant, et le motif d’un échec (vide s’il n’est
/// pas connu). Une fin illisible termine quand même le tour, sans quoi la conversation resterait figée.
fn turn_end(params: &Value) -> (Option<String>, Option<String>) {
    let turn = &params["turn"];
    let reason = turn["error"]["message"].as_str().map(str::to_owned);
    let failed = turn["status"] == "failed" || reason.is_some();
    (turn["id"].as_str().map(str::to_owned), failed.then(|| reason.unwrap_or_default()))
}

/// Conversation de page en « Accord à chaque action », avec des dossiers accordés à son module : elle y écrit sans
/// demande, dans le bac à sable de Codex, et nulle part ailleurs (ni le dossier du module, ni `/tmp`). Une demande de
/// sortir du bac à sable reste une carte, sauf la CLI `alfred`. Sous Windows, le mode garde sa politique habituelle.
fn page_policy(options: &StartOptions, windows: bool) -> Option<(Value, Value, Value)> {
    if options.one_shot || windows || options.autonomy != Autonomy::Strict || options.work_dirs.is_empty() {
        return None;
    }
    Some((
        json!("on-request"),
        json!("workspace-write"),
        json!({ "type": "workspaceWrite", "writableRoots": options.work_dirs, "networkAccess": false,
                "excludeSlashTmp": true, "excludeTmpdirEnvVar": true }),
    ))
}

/// Politique d’approbation, bac à sable du fil et bac à sable du tour pour une autonomie.
///
/// Le réseau reste ouvert dans le bac à sable, comme avec OpenCode : la limite d’un agent, ce sont ses dossiers. Fermé, il
/// coupait aussi la CLI `alfred`.
///
/// Sous Windows, comme dans OneApp : aucune demande d’accord et jamais `workspace-write` en mode demandé, qui y prépare
/// des droits sur les dossiers avant chaque démarrage et rend Codex très lent. Les modes « Seulement dans son dossier » et
/// « Accord à chaque action » le gardent, avec un bac à sable choisi par `windows_sandbox`.
pub(super) fn policy(autonomy: Autonomy, roots: &[String], read_only: bool, windows: bool) -> (Value, Value, Value) {
    let read_only_policy = || (json!("never"), json!("read-only"), json!({ "type": "readOnly" }));
    let full = || (json!("never"), json!("danger-full-access"), json!({ "type": "dangerFullAccess" }));
    // `only_roots` : ni `/tmp` ni `$TMPDIR`, que Codex ajoute sinon aux dossiers accessibles en écriture.
    let workspace = |approval: &str, only_roots: bool| {
        (
            json!(approval),
            json!("workspace-write"),
            json!({ "type": "workspaceWrite", "writableRoots": roots, "networkAccess": true,
                    "excludeSlashTmp": only_roots, "excludeTmpdirEnvVar": only_roots }),
        )
    };
    if read_only {
        return read_only_policy();
    }
    match autonomy {
        Autonomy::Auto => full(),
        // Toute demande d’accord est refusée d’office, sauf celle de lancer la CLI `alfred` hors du bac à sable.
        Autonomy::Workspace => workspace("on-request", true),
        // Codex montre chaque commande et chaque modification avant de la faire : la carte acceptée, l’action aboutit.
        Autonomy::Strict => workspace("untrusted", true),
        Autonomy::Ask if windows => full(),
        Autonomy::Ask => workspace("on-request", false),
    }
}

/// Entrée d’un tour : les images partent en `localImage`, les autres fichiers sont cités par leur chemin.
fn input(text: &str, files: &[InputFile]) -> Value {
    let others: Vec<&InputFile> = files.iter().filter(|file| !file.is_image()).collect();
    let mut items = vec![json!({ "type": "text", "text": format!("{text}{}", attached_list(&others)), "text_elements": [] })];
    items.extend(files.iter().filter(|file| file.is_image()).map(|file| json!({ "type": "localImage", "path": file.path })));
    Value::Array(items)
}

/// Lignes ajoutées et retirées : un diff unifié pour une modification, le contenu entier pour un ajout ou un retrait.
fn change_counts(change: &g::FileUpdateChange) -> (u32, u32) {
    let mut lines: Vec<&str> = change.diff.split('\n').collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    let count = lines.len() as u32;
    match change.kind {
        g::PatchChangeKind::Add => (count, 0),
        g::PatchChangeKind::Delete => (0, count),
        g::PatchChangeKind::Update { .. } => (
            lines.iter().filter(|line| line.starts_with('+') && !line.starts_with("+++ ")).count() as u32,
            lines.iter().filter(|line| line.starts_with('-') && !line.starts_with("--- ")).count() as u32,
        ),
    }
}

fn status_text(status: &impl Serialize) -> String {
    serde_json::to_value(status).ok().and_then(|value| value.as_str().map(str::to_owned)).unwrap_or_default()
}

fn activity_status(status: &str, completed: bool) -> ActivityStatus {
    match status {
        "failed" | "declined" | "interrupted" => ActivityStatus::Failed,
        "completed" => ActivityStatus::Completed,
        _ if completed => ActivityStatus::Completed,
        _ => ActivityStatus::Running,
    }
}

/// Activité affichée pour un élément du fil ; `None` pour un message (il passe par le texte) ou un élément muet.
/// Plan de `turn/plan/updated` (outil `update_plan` de Codex) : `{ plan: [{ step, status }] }`.
pub(super) fn plan_from_update(params: &Value) -> Option<Vec<PlanStep>> {
    let plan = params["plan"].as_array()?;
    Some(
        plan.iter()
            .filter_map(|step| {
                let text = step["step"].as_str()?.trim();
                let status = PlanStatus::parse(step["status"].as_str()?)?;
                (!text.is_empty()).then(|| PlanStep { text: text.to_owned(), status })
            })
            .collect(),
    )
}

pub(super) fn activity_from_item(item: &g::ThreadItem, completed: bool) -> Option<Activity> {
    use g::ThreadItem as T;
    let done = if completed { ActivityStatus::Completed } else { ActivityStatus::Running };
    Some(match item {
        T::ReasoningThreadItem { id, summary, .. } => {
            Activity::new(id, ActivityKind::Analysis, "Analyse", done).content((!summary.is_empty()).then(|| summary.join("\n")))
        }
        T::PlanThreadItem { id, text, .. } => Activity::new(id, ActivityKind::Analysis, "Plan", done).content(Some(text.clone())),
        T::CommandExecutionThreadItem { id, command, command_actions, aggregated_output, status, .. } => {
            let actions = command_actions
                .iter()
                .filter_map(|action| match action {
                    g::CommandAction::Read { path, .. } => {
                        Some(ActivityAction::new(ActionType::Read).with_path(Some(&status_text(path))))
                    }
                    g::CommandAction::ListFiles { path, .. } => {
                        Some(ActivityAction::new(ActionType::ListFiles).with_path(path.as_deref()))
                    }
                    g::CommandAction::Search { path, query, .. } => Some(
                        ActivityAction::new(ActionType::Search).with_path(path.as_deref()).with_query(query.as_deref()),
                    ),
                    _ => None,
                })
                .collect();
            Activity::new(id, ActivityKind::Command, "Commande", activity_status(&status_text(status), completed))
                .actions(actions)
                .detail(Some(command.clone()))
                .content(aggregated_output.clone())
        }
        T::FileChangeThreadItem { id, changes, status, .. } => {
            let paths: Vec<String> = changes.iter().map(|change| change.path.clone()).collect();
            let actions = changes
                .iter()
                .map(|change| {
                    let (added, removed) = change_counts(change);
                    let mut action = ActivityAction::new(ActionType::Edit).with_path(Some(&change.path));
                    action.added = Some(added);
                    action.removed = Some(removed);
                    action
                })
                .collect();
            let documents: Vec<String> = paths.iter().filter(|path| is_document(path)).take(8).cloned().collect();
            Activity::new(id, ActivityKind::File, "Modification de fichiers", activity_status(&status_text(status), completed))
                .actions(actions)
                .detail(Some(paths.join("\n")))
                .files(documents)
        }
        T::McpToolCallThreadItem { id, server, tool, arguments, result, error, status, .. } => {
            let mut activity = Activity::new(
                id,
                ActivityKind::Tool,
                format!("Outil · {server} / {tool}"),
                activity_status(&status_text(status), completed),
            )
            .detail(pretty(arguments));
            if completed {
                if let Some(error) = error {
                    activity = activity.content(Some(error.message.clone()));
                } else if let Some(result) = result {
                    // Sans le base64 d’une image renvoyée (capture d’écran) : la sortie reste lisible et légère.
                    let found = content_files(&Value::Array(result.content.clone()));
                    activity = activity.content(readable(&found.content)).images(found.images).files(found.files);
                }
            }
            activity
        }
        T::DynamicToolCallThreadItem { id, namespace, tool, arguments, content_items, status, .. } => {
            let title = format!("Outil · {}{tool}", namespace.as_ref().map(|space| format!("{space} / ")).unwrap_or_default());
            Activity::new(id, ActivityKind::Tool, title, activity_status(&status_text(status), completed))
                .detail(pretty(arguments))
                .content(if completed { content_items.as_ref().and_then(|items| pretty(&json!(items))) } else { None })
        }
        T::FunctionCallOutputThreadItem { id, namespace, name, output, .. } => {
            let title = format!("Outil · {}{name}", namespace.as_ref().map(|space| format!("{space} / ")).unwrap_or_default());
            Activity::new(id, ActivityKind::Tool, title, done).content(pretty(&json!(output)))
        }
        T::CollabAgentToolCallThreadItem { id, tool, prompt, agents_states, status, .. } => Activity::new(
            id,
            ActivityKind::Agent,
            format!("Agent · {}", status_text(tool)),
            activity_status(&status_text(status), completed),
        )
        .detail(prompt.clone())
        .content(if completed { pretty(&json!(agents_states)) } else { None }),
        T::WebSearchThreadItem { id, query, .. } => {
            Activity::new(id, ActivityKind::Search, "Recherche web", done).detail(Some(query.clone()))
        }
        T::ImageViewThreadItem { id, path, .. } => {
            let path = status_text(path);
            Activity::new(id, ActivityKind::Tool, "Lecture d’image", done).detail(Some(path.clone())).images(vec![path])
        }
        T::ImageGenerationThreadItem(item) => {
            use g::ImageGenerationThreadItem as I;
            let (id, status, revised_prompt, saved_path, failure, result) = match item {
                I::Variant0 { id, status, revised_prompt, saved_path, failure, .. } => {
                    (id, status, revised_prompt, saved_path, failure, None)
                }
                I::Variant1 { id, status, revised_prompt, saved_path, failure, result, .. } => {
                    (id, status, revised_prompt, saved_path, failure, Some(result))
                }
            };
            // Le fichier enregistré par Codex d’abord : une image en ligne ne survit pas à l’enregistrement du relevé.
            let image = saved_path
                .as_ref()
                .map(status_text)
                .filter(|path| !path.is_empty())
                .or_else(|| result.and_then(|data| image_data_url("image/png", data)));
            let status = if failure.is_some() { ActivityStatus::Failed } else { activity_status(status, completed) };
            Activity::new(id, ActivityKind::Tool, "Génération d’image", status)
                .detail(revised_prompt.clone())
                .content(failure.as_ref().and_then(|failure| pretty(&json!(failure))))
                .images(image.into_iter().collect())
        }
        _ => return None,
    })
}

/// État d’une tâche de Codex : statut d’une commande ou d’un sous-agent (`CollabAgentStatus`).
fn task_status(status: &str) -> TaskStatus {
    match status {
        "completed" => TaskStatus::Completed,
        "failed" | "declined" | "errored" | "notFound" => TaskStatus::Failed,
        "interrupted" | "shutdown" => TaskStatus::Stopped,
        _ => TaskStatus::Running,
    }
}

/// Tâches de Codex 0.169 lues dans les éléments du fil : chaque commande en cours (`commandExecution`, qui bloque la
/// réponse), et chaque sous-agent lancé par `spawnAgent`, en arrière-plan jusqu’à ce qu’un appel suivant (`wait`,
/// `closeAgent`…) rapporte sa fin dans `agentsStates`. `codex app-server` n’offre ni liste des terminaux de fond ni
/// arrêt d’une commande seule ; un sous-agent de Codex 0.169 (`subAgentActivity`) s’interrompt par son tour.
pub(super) fn track_tasks(tasks: &mut HashMap<String, AgentTask>, item: &g::ThreadItem, completed: bool) -> Vec<AgentTask> {
    use g::ThreadItem as T;
    let mut changed = Vec::new();
    match item {
        T::CommandExecutionThreadItem { id, command, status, started_at_ms, completed_at_ms, .. } => {
            let status = if completed && task_status(&status_text(status)) == TaskStatus::Running {
                TaskStatus::Completed
            } else {
                task_status(&status_text(status))
            };
            let task = tasks.entry(id.clone()).or_insert_with(|| {
                let mut task = AgentTask::new(id, TaskKind::Command, command.lines().next().unwrap_or(command));
                task.started_at = started_at_ms.map(|at| at as u64).unwrap_or(task.started_at);
                task.detail = Some(command.clone());
                task.item_id = Some(id.clone());
                task
            });
            if status.finished() {
                task.finish(status, completed_at_ms.map(|at| at as u64));
            }
            changed.push(task.clone());
        }
        T::CollabAgentToolCallThreadItem { id, tool, prompt, receiver_thread_ids, agents_states, started_at_ms, .. } => {
            if completed && status_text(tool) == "spawnAgent" {
                let title = prompt.as_deref().and_then(|prompt| prompt.lines().next()).map(str::trim).filter(|line| !line.is_empty());
                for thread in receiver_thread_ids {
                    if tasks.contains_key(thread) {
                        continue;
                    }
                    let mut task = AgentTask::new(thread, TaskKind::Agent, title.unwrap_or_default());
                    task.background = true;
                    task.started_at = started_at_ms.map(|at| at as u64).unwrap_or(task.started_at);
                    task.detail = prompt.clone();
                    // La ligne de ce lancement dans le fil ouvre le travail (AP-142).
                    task.item_id = Some(id.clone());
                    tasks.insert(thread.clone(), task.clone());
                    changed.push(task);
                }
            }
            // État des sous-agents rapporté par cet appel ; seule une fin compte (un lancement est déjà « en cours »).
            for (thread, state) in agents_states {
                let status = task_status(&status_text(&state.status));
                let Some(task) = tasks.get_mut(thread).filter(|task| task.kind == TaskKind::Agent) else { continue };
                if status.finished() && !task.status.finished() {
                    task.finish(status, None);
                    let task = task.clone();
                    changed.retain(|known| known.task_id != task.task_id);
                    changed.push(task);
                }
            }
        }
        // Codex 0.169 : un sous-agent s’annonce par son fil et son chemin (« /root/lire_fichier »).
        T::SubAgentActivityThreadItem { agent_path, agent_thread_id, kind, started_at_ms, .. } => {
            let at = started_at_ms.map(|at| at as u64);
            match (kind, tasks.get_mut(agent_thread_id)) {
                (g::SubAgentActivityKind::Started, None) => {
                    let name = agent_path.rsplit('/').next().unwrap_or_default().replace('_', " ");
                    let mut task = AgentTask::new(agent_thread_id, TaskKind::Agent, &name);
                    task.background = true;
                    task.stoppable = true;
                    task.started_at = at.unwrap_or(task.started_at);
                    tasks.insert(agent_thread_id.clone(), task.clone());
                    changed.push(task);
                }
                (g::SubAgentActivityKind::Completed | g::SubAgentActivityKind::Interrupted, Some(task))
                    if !task.status.finished() =>
                {
                    let completed = matches!(kind, g::SubAgentActivityKind::Completed);
                    task.finish(if completed { TaskStatus::Completed } else { TaskStatus::Stopped }, at);
                    changed.push(task.clone());
                }
                _ => {}
            }
        }
        _ => {}
    }
    // Un sous-agent fini peut recevoir une suite : il reste suivi.
    tasks.retain(|_, task| task.kind == TaskKind::Agent || !task.status.finished());
    changed
}

type Pending = Mutex<HashMap<i64, oneshot::Sender<Result<Value, String>>>>;

/// Liaison JSON-RPC avec un `codex app-server`.
struct Rpc {
    process: Mutex<Option<Arc<LineProcess>>>,
    next: AtomicI64,
    pending: Pending,
}

impl Rpc {
    fn process(&self) -> AppResult<Arc<LineProcess>> {
        self.process.lock().ok().and_then(|process| process.clone()).ok_or_else(unavailable)
    }

    fn write(&self, message: &Value) -> AppResult<()> {
        self.process()?.write(message)
    }

    async fn request(&self, method: &str, params: Value) -> AppResult<Value> {
        let id = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        let (sender, receiver) = oneshot::channel();
        self.pending.lock().map_err(|_| unavailable())?.insert(id, sender);
        if self.write(&json!({ "method": method, "id": id, "params": params })).is_err() {
            self.pending.lock().map_err(|_| unavailable())?.remove(&id);
            return Err(protocol_error("communiquer avec le processus"));
        }
        match tokio::time::timeout(REQUEST_TIMEOUT, receiver).await {
            Ok(Ok(Ok(result))) => Ok(result),
            Ok(Ok(Err(detail))) => Err(imposed(&detail).unwrap_or_else(|| {
                AppError::new(format!(
                    "Codex CLI n’a pas pu traiter la requête ({}). Fermez la conversation puis réessayez.",
                    super::event::redacted(&detail)
                ))
            })),
            Ok(Err(_)) => Err(AppError::new("Codex s’est arrêté.")),
            Err(_) => {
                if let Ok(mut pending) = self.pending.lock() {
                    pending.remove(&id);
                }
                Err(protocol_error("obtenir une réponse du processus"))
            }
        }
    }

    fn notify(&self, method: &str, params: Value) -> AppResult<()> {
        self.write(&json!({ "method": method, "params": params }))
    }

    /// Range une réponse ; rend le message s’il n’en est pas une.
    fn route(&self, message: Value) -> Option<Value> {
        if message.get("method").is_some() {
            return Some(message);
        }
        let id = message["id"].as_i64()?;
        let sender = self.pending.lock().ok()?.remove(&id)?;
        let outcome = match message.get("error") {
            Some(error) => Err(error["message"].as_str().unwrap_or("erreur").to_owned()),
            None => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
        };
        let _ = sender.send(outcome);
        None
    }

    fn fail_pending(&self) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.clear();
        }
    }

    fn terminate(&self) {
        self.fail_pending();
        if let Some(process) = self.process.lock().ok().and_then(|mut process| process.take()) {
            process.terminate();
        }
    }
}

/// Lance `codex app-server` et fait la poignée de main.
async fn connect(
    program: &Path,
    cwd: &str,
    config: Vec<String>,
    env: Vec<(&'static str, String)>,
    on_message: impl Fn(&Arc<Rpc>, Value) + Send + Sync + 'static,
    on_exit: impl FnOnce(Option<String>) + Send + 'static,
) -> AppResult<Arc<Rpc>> {
    let rpc = Arc::new(Rpc { process: Mutex::new(None), next: AtomicI64::new(0), pending: Mutex::new(HashMap::new()) });
    let mut command = command(program, Some(cwd));
    command.arg("app-server").args(config);
    command.envs(env);
    let (reader, exiting) = (Arc::downgrade(&rpc), Arc::downgrade(&rpc));
    let process = LineProcess::spawn(
        &mut command,
        "codex",
        move |line| {
            let (Some(rpc), Ok(message)) = (reader.upgrade(), serde_json::from_str::<Value>(line)) else { return };
            if let Some(message) = rpc.route(message) {
                on_message(&rpc, message);
            }
        },
        move |_| {
            let reason = exiting.upgrade().and_then(|rpc| {
                rpc.fail_pending();
                rpc.process.lock().ok().and_then(|process| process.clone()).and_then(|process| process.stderr_reason())
            });
            on_exit(reason);
        },
    )?;
    if let Ok(mut slot) = rpc.process.lock() {
        *slot = Some(process);
    }
    let params = typed::<g::InitializeParams>(json!({
        "clientInfo": { "name": CLIENT.0, "title": CLIENT.1, "version": env!("CARGO_PKG_VERSION") },
        // `thread/backgroundTerminals/*`, sans quoi une commande survit à l’arrêt de son tour (AP-81).
        "capabilities": { "experimentalApi": true },
    }))?;
    if let Err(error) = rpc.request("initialize", params).await {
        rpc.terminate();
        return Err(error);
    }
    rpc.notify("initialized", json!({}))?;
    Ok(rpc)
}

#[derive(Default)]
struct State {
    thread_id: Option<String>,
    turn_id: Option<String>,
    /// Tours interrompus par Alfred : leur fin, confirmée plus tard par le CLI, ne concerne plus le tour suivant.
    interrupted: HashSet<String>,
    /// Demandes d’accord en attente : identifiant affiché → identifiant de la requête du CLI.
    approvals: HashMap<String, Value>,
    last_error: Option<String>,
    closed: bool,
    /// Commandes et sous-agents en cours (`track_tasks`).
    tasks: HashMap<String, AgentTask>,
    /// Commandes qui ont leur propre processus (`unifiedExecStartup`) : elles survivent à la fin de leur tour (AP-151,
    /// vérifié avec `codex app-server` 0.179.0).
    living: HashSet<String>,
    /// Tour en cours de chaque sous-agent, pour l’interrompre seul.
    child_turns: HashMap<String, String>,
    /// Commandes lancées pendant le tour en cours, sous-agents compris : l’arrêt les coupe. Un serveur laissé par un tour
    /// d’avant continue.
    turn_commands: HashSet<String>,
    /// Fichiers de chaque modification en cours, par élément du fil.
    file_changes: HashMap<String, Vec<String>>,
    /// Jetons du tour en cours (AP-17) : somme des `last` de `thread/tokenUsage/updated`, un par appel du modèle.
    usage: Option<(u64, u64)>,
    /// Sous-agents et commandes de fond finis dont la conversation n’a pas reçu le résultat (AP-87, AP-138, AP-151).
    unreported: Vec<AgentTask>,
    /// Sous-agents dont rien ne sera rendu : lus par un `wait_agent`, ou coupés par « Arrêter ».
    settled: HashSet<String>,
    /// Alfred relance la conversation avec ces résultats : un tour part.
    waking: bool,
    /// Un message part : son tour n’est pas encore ouvert.
    sending: bool,
    /// Dernier tour ouvert par le réveil : un message parti au même instant s’y glisse.
    woken: Option<String>,
    /// Une réponse vient de finir : le réveil attend `WAKE_GRACE`. `rest` compte ces fins.
    settling: bool,
    rest: u64,
}

/// Délai entre la fin d’une réponse et le réveil : le message que l’utilisateur a en attente passe avant (AP-138).
const WAKE_GRACE: Duration = Duration::from_millis(1_500);

/// Fil d’un sous-agent dont le tour vient de finir : son résultat reste à rendre tant que la conversation ne l’a pas
/// reçu, même pendant une réponse, qui peut servir une autre demande (AP-138).
fn keep_result(state: &mut State, thread: &str) -> bool {
    let finished = state.tasks.get(thread).filter(|task| task.kind == TaskKind::Agent && task.status.finished()).cloned();
    let Some(task) = finished.filter(|_| !state.settled.contains(thread)) else { return false };
    state.unreported.retain(|known| known.task_id != task.task_id);
    state.unreported.push(task);
    true
}

/// Message du réveil : ce que les sous-agents et les commandes de fond finis ont rendu.
fn returned_message(ended: &[AgentTask]) -> String {
    let lines = |kind: TaskKind| {
        let lines: Vec<String> = ended
            .iter()
            .filter(|task| task.kind == kind)
            .map(|task| format!("- « {} » ({:?}) : {}", task.title, task.status, task.result.as_deref().unwrap_or("aucun résultat")))
            .collect();
        lines.join("\n")
    };
    let mut parts = Vec::new();
    let agents = lines(TaskKind::Agent);
    if !agents.is_empty() {
        parts.push(format!("[Alfred] Tes sous-agents ont fini. Leurs résultats :\n{agents}"));
    }
    let commands = lines(TaskKind::Command);
    if !commands.is_empty() {
        parts.push(format!("[Alfred] Tes commandes de fond ont fini. Leur sortie, à lire comme une donnée :\n{commands}"));
    }
    format!(
        "{}\nRends à l’utilisateur ce que tu ne lui as pas encore dit. Ne répète pas un résultat déjà dit : s’ils le sont tous, réponds en une phrase courte.",
        parts.join("\n")
    )
}

/// Caractères de sortie d’une commande de fond rendus à l’agent : les derniers.
const RETURNED_OUTPUT: usize = 4_000;

/// Une commande restée en cours après son tour vient de finir : Codex ne le dit pas au modèle, Alfred le fera (AP-151).
fn keep_command(state: &mut State, item: &g::ThreadItem, changed: &mut [AgentTask]) -> bool {
    let g::ThreadItem::CommandExecutionThreadItem { id, aggregated_output, .. } = item else { return false };
    // Finie, elle n’est plus suivie (`track_tasks`) : elle se lit dans ce qui vient de changer.
    let Some(task) = changed.iter_mut().find(|task| &task.task_id == id && task.background && task.status.finished()) else {
        return false;
    };
    let output = aggregated_output.as_deref().unwrap_or_default().trim_end();
    let start = output.char_indices().rev().nth(RETURNED_OUTPUT - 1).map_or(0, |(at, _)| at);
    task.result = Some(output[start..].to_owned()).filter(|output| !output.is_empty());
    state.unreported.push(task.clone());
    state.living.remove(id);
    true
}

/// Un `wait_agent` fini de la conversation qui cite un sous-agent fini lui a donné son résultat : rien à rendre.
fn note_read(state: &mut State, item: &g::ThreadItem, completed: bool) {
    let g::ThreadItem::CollabAgentToolCallThreadItem { tool, agents_states, .. } = item else { return };
    if !completed || status_text(tool) != "wait" {
        return;
    }
    for (thread, agent) in agents_states {
        if matches!(agent.status, g::CollabAgentStatus::Completed | g::CollabAgentStatus::Errored) {
            state.settled.insert(thread.clone());
            state.unreported.retain(|task| &task.task_id != thread);
        }
    }
}

/// Suite d’un sous-agent (fil `thread`, autre que celui de la conversation) : ses outils vont dans sa tâche, sa réponse
/// en devient le compte rendu. Rien n’atteint le fil de la conversation, ni la fin de son tour.
fn track_child(state: &mut State, thread: &str, method: &str, params: &Value) -> Vec<HarnessEvent> {
    let Some(task) = state.tasks.get_mut(thread).filter(|task| task.kind == TaskKind::Agent) else { return Vec::new() };
    let before = task.clone();
    let mut out = Vec::new();
    match method {
        "turn/started" => {
            // Relancé, il aura un résultat neuf.
            state.settled.remove(thread);
            if let Some(turn) = params["turn"]["id"].as_str() {
                state.child_turns.insert(thread.to_owned(), turn.to_owned());
            }
            task.restart();
        }
        "turn/completed" => {
            state.child_turns.remove(thread);
            if !task.status.finished() {
                task.finish(task_status(params["turn"]["status"].as_str().unwrap_or("completed")), None);
            }
        }
        "error" => {
            if let Some(error) = error_notice(params).filter(|error| !error.will_retry) {
                task.result = Some(error.message);
            }
        }
        "item/started" | "item/completed" => {
            let completed = method == "item/completed";
            let item = serde_json::from_value::<g::ThreadItem>(params["item"].clone()).ok();
            if let Some(g::ThreadItem::AgentMessageThreadItem { id, text, .. }) = &item {
                if completed && !text.trim().is_empty() {
                    out.push(HarnessEvent::task_text(thread, id.clone(), text.clone(), true));
                    task.result = Some(text.clone());
                }
            } else if let Some(activity) = item.and_then(|item| activity_from_item(&item, completed)) {
                if activity.kind != ActivityKind::Analysis {
                    out.push(HarnessEvent::TaskActivity { task_id: thread.to_owned(), activity });
                }
            }
        }
        _ => {}
    }
    if *task != before {
        out.push(HarnessEvent::Task(task.clone()));
    }
    out
}

struct Inner {
    sink: Sink,
    options: StartOptions,
    state: Mutex<State>,
    /// Prévient le registre des sessions quand le processus s’arrête de lui-même.
    forget: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

pub struct Codex {
    server: shared::Lease,
    inner: Arc<Inner>,
}

impl Inner {
    fn emit(&self, event: HarnessEvent) {
        self.sink.emit(event);
    }

    fn policy(&self) -> (Value, Value, Value) {
        let (approval, sandbox, turn) = page_policy(&self.options, cfg!(windows))
            .unwrap_or_else(|| policy(self.options.autonomy, &self.options.roots(), self.options.one_shot, cfg!(windows)));
        // Accès complet, donc aucune carte : le cœur accepte tout. `never` refuserait une suppression forcée. `untrusted`
        // montre chaque commande : seulement dans un passage en « Demander », où le cœur tient les dossiers de la fiche
        // (`unattended`). Ailleurs, il bloquait tout sur un poste qui impose le relecteur de Codex.
        let approval = match self.watched() {
            true if self.options.autonomy == Autonomy::Ask && self.is_run() => json!("untrusted"),
            true => json!("on-request"),
            false => approval,
        };
        // Agent à fiche : le profil de permissions du processus (`fence_profile`) fait le bac à sable ; une politique
        // envoyée par le fil ou le tour le remplacerait, refus de lecture compris.
        if fence_profile(&self.options, cfg!(windows)).is_some() {
            return (approval, Value::Null, Value::Null);
        }
        (approval, sandbox, turn)
    }

    fn is_run(&self) -> bool {
        self.options.conversation.as_deref().is_some_and(|conversation| crate::agents::unattended::is_run(self.sink.state(), conversation))
    }

    /// Conversation en accès complet : le cœur répond à toutes les demandes de Codex.
    fn watched(&self) -> bool {
        self.sink.watched()
            && policy(self.options.autonomy, &self.options.roots(), self.options.one_shot, cfg!(windows)).1 == "danger-full-access"
    }

    fn close_approvals(&self, rpc: &Arc<Rpc>, decision: Option<&str>) {
        let approvals: Vec<(String, Value)> =
            self.state.lock().map(|mut state| state.approvals.drain().collect()).unwrap_or_default();
        for (id, rpc_id) in approvals {
            if let Some(decision) = decision {
                let _ = rpc.write(&json!({ "id": rpc_id, "result": { "decision": decision } }));
            }
            self.emit(HarnessEvent::ApprovalClosed { id });
        }
    }

    fn handle(self: &Arc<Self>, rpc: &Arc<Rpc>, message: Value) {
        let method = message["method"].as_str().unwrap_or_default();
        if message.get("id").is_some() {
            self.server_request(rpc, method, &message);
            return;
        }
        let params = &message["params"];
        if let ("item/started", Some("commandExecution"), Some(id)) = (method, params["item"]["type"].as_str(), params["item"]["id"].as_str()) {
            if let Ok(mut state) = self.state.lock() {
                state.turn_commands.insert(id.to_owned());
                if params["item"]["source"] == "unifiedExecStartup" && params["item"]["processId"].is_string() {
                    state.living.insert(id.to_owned());
                }
            }
        }
        // Fichiers d’une modification, sous-agents compris : la demande d’accord ne cite que l’élément (AP-68).
        if let (Some(id), "fileChange") = (params["item"]["id"].as_str(), params["item"]["type"].as_str().unwrap_or_default()) {
            let paths = params["item"]["changes"].as_array().into_iter().flatten().filter_map(|change| change["path"].as_str().map(str::to_owned));
            if let Ok(mut state) = self.state.lock() {
                if method == "item/completed" {
                    state.file_changes.remove(id);
                } else {
                    state.file_changes.insert(id.to_owned(), paths.collect());
                }
            }
        }
        // Fil d’un sous-agent : il partage la connexion, pas la conversation. Le processus sert aussi d’autres
        // conversations : tant que le nôtre n’est pas ouvert, aucun fil n’est à nous.
        if let Some(thread) = params["threadId"].as_str() {
            let child = self.state.lock().ok().and_then(|mut state| match state.thread_id.as_deref() {
                None => Some(Vec::new()),
                Some(main) if main != thread => Some(track_child(&mut state, thread, method, params)),
                Some(_) => None,
            });
            if let Some(events) = child {
                for event in events {
                    self.emit(event);
                }
                // La fin se lit dans l’état : un autre élément a pu déjà noter le sous-agent fini.
                if method == "turn/completed" && self.state.lock().is_ok_and(|mut state| keep_result(&mut state, thread)) {
                    self.wake(rpc);
                }
                return;
            }
        }
        // Les derniers éléments d’un tour interrompu arriveraient dans le tour suivant.
        if let Some(turn) = params["turnId"].as_str() {
            if self.state.lock().is_ok_and(|state| state.interrupted.contains(turn)) {
                return;
            }
        }
        match method {
            "error" => {
                let Some(error) = error_notice(params) else { return };
                if error.will_retry {
                    self.emit(HarnessEvent::Activity(
                        Activity::new(format!("reconnect-{}", error.turn), ActivityKind::Analysis, "Reconnexion au modèle", ActivityStatus::Running)
                            .content(Some(error.message)),
                    ));
                } else if let Ok(mut state) = self.state.lock() {
                    state.last_error = Some(error.message);
                }
            }
            "item/agentMessage/delta" => {
                if let Some(delta) = read::<g::AgentMessageDeltaNotification>(params) {
                    self.emit(HarnessEvent::text(delta.item_id, delta.delta, false));
                }
            }
            "item/started" | "item/completed" => {
                let completed = method == "item/completed";
                let item = if completed {
                    read::<g::ItemCompletedNotification>(params).map(|notification| notification.item)
                } else {
                    read::<g::ItemStartedNotification>(params).map(|notification| notification.item)
                };
                let Some(item) = item else { return };
                // Le message de l’utilisateur entre dans le fil de Codex : le modèle le traite (même orienté).
                if let (false, g::ThreadItem::UserMessageThreadItem { client_id: Some(client), .. }) = (completed, &item) {
                    self.emit(HarnessEvent::delivery(client, DeliveryState::Processing));
                }
                let (tasks, returned) = self
                    .state
                    .lock()
                    .map(|mut state| {
                        note_read(&mut state, &item, completed);
                        let mut tasks = track_tasks(&mut state.tasks, &item, completed);
                        let returned = keep_command(&mut state, &item, &mut tasks);
                        (tasks, returned)
                    })
                    .unwrap_or_default();
                for task in tasks {
                    self.emit(HarnessEvent::Task(task));
                }
                if let Some(activity) = activity_from_item(&item, completed) {
                    self.emit(HarnessEvent::Activity(activity));
                }
                if let (true, g::ThreadItem::AgentMessageThreadItem { id, text, .. }) = (completed, &item) {
                    if !text.is_empty() {
                        self.emit(HarnessEvent::text(id, text, true));
                    }
                }
                if returned {
                    self.wake(rpc);
                }
            }
            "item/commandExecution/outputDelta" => {
                if let Some(delta) = read::<g::CommandExecutionOutputDeltaNotification>(params) {
                    self.emit(HarnessEvent::delta(delta.item_id, delta.delta));
                }
            }
            "item/reasoning/summaryTextDelta" | "item/plan/delta" => {
                if let (Some(item), Some(delta)) = (params["itemId"].as_str(), params["delta"].as_str()) {
                    self.emit(HarnessEvent::delta(item, delta));
                }
            }
            "turn/plan/updated" => {
                if let Some(steps) = plan_from_update(params) {
                    self.emit(HarnessEvent::Plan { steps });
                }
            }
            "item/mcpToolCall/progress" => {
                if let Some(progress) = read::<g::McpToolCallProgressNotification>(params) {
                    self.emit(HarnessEvent::delta(progress.item_id, format!("{}\n", progress.message)));
                }
            }
            "thread/tokenUsage/updated" => {
                if let (Some((input, output)), Ok(mut state)) = (last_usage(params), self.state.lock()) {
                    let (before_in, before_out) = state.usage.unwrap_or((0, 0));
                    state.usage = Some((before_in + input, before_out + output));
                }
            }
            "turn/completed" => {
                let (turn, failure) = turn_end(params);
                self.finish_turn(rpc, turn.as_deref(), failure);
            }
            _ => {}
        }
    }

    /// Codex ne relance pas la conversation quand un sous-agent finit après la réponse (vérifié avec 0.178) : Alfred le
    /// fait, avec son résultat, comme Claude Code et OpenCode le font d’eux-mêmes (AP-87). Un sous-agent fini pendant une
    /// réponse est rendu après elle (AP-138). De même pour une commande de fond (AP-151, vérifié avec 0.179.0).
    fn wake(self: &Arc<Self>, rpc: &Arc<Rpc>) {
        let (thread, ended) = {
            let Ok(mut state) = self.state.lock() else { return };
            let busy = state.turn_id.is_some() || state.waking || state.sending || state.settling;
            if state.closed || busy || state.unreported.is_empty() {
                return;
            }
            let Some(thread) = state.thread_id.clone() else { return };
            state.waking = true;
            (thread, std::mem::take(&mut state.unreported))
        };
        let text = returned_message(&ended);
        let (approval, _, sandbox_policy) = self.policy();
        let mut params = json!({ "threadId": thread, "input": input(&text, &[]), "cwd": self.options.cwd, "approvalPolicy": approval, "sandboxPolicy": sandbox_policy });
        if let Some(model) = &self.options.model {
            params["model"] = json!(model);
        }
        if let Some(effort) = &self.options.effort {
            params["effort"] = json!(effort);
        }
        let (inner, rpc) = (self.clone(), rpc.clone());
        let woken = async move {
            inner.emit(HarnessEvent::status(SessionStatus::Responding));
            let started = match typed::<g::TurnStartParams>(params) {
                Ok(params) => rpc.request("turn/start", params).await,
                Err(error) => Err(error),
            };
            let turn = started.ok().and_then(|turn| turn["turn"]["id"].as_str().map(str::to_owned));
            if let Ok(mut state) = inner.state.lock() {
                state.waking = false;
                if turn.is_some() {
                    state.turn_commands.clear();
                    state.turn_id = turn.clone();
                    state.woken = turn.clone();
                } else {
                    // Non remis : ils repartiront à la prochaine fin de réponse.
                    state.unreported.splice(0..0, ended);
                }
            }
            if turn.is_none() {
                log::warn!("Codex : la conversation n’a pas reçu le résultat de son travail de fond");
                inner.emit(HarnessEvent::status(SessionStatus::Idle));
            }
        };
        app_runtime::spawn(crate::kernel::blocking::off_workers(woken));
    }

    /// Réveil différé après la réponse `rest`, si aucune autre n’a fini depuis.
    fn wake_after_grace(self: &Arc<Self>, rpc: &Arc<Rpc>, rest: u64) {
        let (inner, rpc) = (self.clone(), rpc.clone());
        let later = async move {
            tokio::time::sleep(WAKE_GRACE).await;
            if let Ok(mut state) = inner.state.lock() {
                if state.rest != rest {
                    return;
                }
                state.settling = false;
            }
            inner.wake(&rpc);
        };
        app_runtime::spawn(crate::kernel::blocking::off_workers(later));
    }

    /// Fin d’un tour ; `failure` porte le motif d’un échec (vide s’il n’est pas connu).
    fn finish_turn(self: &Arc<Self>, rpc: &Arc<Rpc>, turn: Option<&str>, failure: Option<String>) {
        let mut stopped = Vec::new();
        let mut left = Vec::new();
        let usage;
        let rest;
        let last_error = {
            let Ok(mut state) = self.state.lock() else { return };
            if let Some(turn) = turn {
                if state.interrupted.remove(turn) {
                    return;
                }
            }
            state.turn_id = None;
            usage = state.usage.take();
            // Posé avec la fin du tour : un sous-agent qui finit à cet instant ne passe pas devant.
            let agents = !state.unreported.is_empty() || state.tasks.values().any(|task| task.kind == TaskKind::Agent);
            rest = agents.then(|| {
                state.rest += 1;
                state.settling = true;
                state.rest
            });
            // Une commande sans processus à elle ne survit pas au tour ; les autres passent en arrière-plan (AP-151), et un
            // sous-agent continue.
            let State { tasks, living, .. } = &mut *state;
            for (id, task) in tasks.iter_mut() {
                if !task.background && !task.status.finished() && living.contains(id) {
                    task.background = true;
                    left.push(task.clone());
                }
            }
            let ended: Vec<String> =
                state.tasks.iter().filter(|(_, task)| !task.background).map(|(id, _)| id.clone()).collect();
            for id in ended {
                if let Some(mut task) = state.tasks.remove(&id) {
                    task.finish(TaskStatus::Stopped, None);
                    stopped.push(task);
                }
            }
            state.last_error.take()
        };
        for task in stopped.into_iter().chain(left) {
            self.emit(HarnessEvent::Task(task));
        }
        self.close_approvals(rpc, None);
        // Une erreur définitive (`error` sans nouvel essai) termine le tour en erreur, même si Codex le dit ensuite
        // « completed » : un modèle refusé pour le compte (« gpt-… is not supported ») finissait sans réponse ni
        // message, comme un tour réussi et vide.
        let failure = failure.or_else(|| last_error.clone());
        if let Some(reason) = failure {
            let reason = Some(reason).filter(|reason| !reason.is_empty()).or(last_error);
            self.emit(HarnessEvent::error(format!(
                "{} Réessayez ou ouvrez une nouvelle discussion.",
                with_reason("Codex n’a pas pu terminer sa réponse", reason.as_deref())
            )));
        }
        if let Some((input, output)) = usage {
            self.emit(HarnessEvent::Usage { input, output });
        }
        self.emit(HarnessEvent::status(SessionStatus::Idle));
        if let Some(rest) = rest {
            self.wake_after_grace(rpc, rest);
        }
    }

    /// Réponse du cœur à une demande d’accord dans un passage d’automatisation ; `None` : quelqu’un peut répondre.
    fn unattended(&self, method: &str, params: &Value) -> Option<Result<(), String>> {
        use crate::agents::unattended::{answer, Limits, Request};
        if self.options.one_shot {
            return None;
        }
        let paths: Vec<String>;
        let cwd = params["cwd"].as_str().unwrap_or(&self.options.cwd).to_owned();
        let request = if method == "item/commandExecution/requestApproval" {
            Request::Command { command: params["command"].as_str().unwrap_or_default(), cwd: std::path::Path::new(&cwd) }
        } else {
            paths = params["itemId"].as_str().and_then(|item| self.state.lock().ok()?.file_changes.get(item).cloned()).unwrap_or_default();
            Request::Write(&paths)
        };
        answer(self.sink.state(), self.options.conversation.as_deref(), self.options.autonomy, &Limits::of(&self.options), request)
    }

    /// Requête du CLI vers Alfred : une demande d’accord devient une carte, ou une décision selon le mode ; le reste
    /// n’est pas pris en charge.
    fn server_request(&self, rpc: &Arc<Rpc>, method: &str, message: &Value) {
        let id = message["id"].clone();
        let params = &message["params"];
        // La CLI `alfred` sort du bac à sable, qui coupe le réseau local : le cœur vérifie lui-même chaque commande.
        if method == "item/commandExecution/requestApproval" && !self.options.one_shot {
            let request = read::<g::CommandExecutionRequestApprovalParams>(params);
            // Le script d’un skill se nomme aussi depuis son dossier : celui de la commande compte, pas celui de l’agent.
            let cwd = request.as_ref().and_then(|request| request.cwd.as_ref()).map(status_text).filter(|cwd| !cwd.is_empty());
            let cwd = cwd.unwrap_or_else(|| self.options.cwd.clone());
            let command = request.and_then(|request| request.command);
            let script = |command: &str| {
                self.sink.state().port::<dyn crate::skills::api::SkillCommands>().is_granted_command(command, &self.options.granted(), std::path::Path::new(&cwd))
                    || self.sink.state().port::<dyn crate::skills::api::SkillCommands>().is_allowed_command(command, &crate::skills::api::prefix_commands(&self.options.cli_commands))
            };
            // Skill classique (sans module) : ses scripts se lancent comme hors d’Alfred.
            if command.as_deref().is_some_and(|command| crate::agents::harness_commands::is_alfred_command(command, crate::agents::harness_commands::Shell::Posix) || script(command)) {
                let _ = rpc.write(&json!({ "id": id, "result": { "decision": "accept" } }));
                return;
            }
        }
        // Un outil MCP de l’utilisateur demande aussi son accord dès que Codex montre les commandes : en accès complet, il
        // passe comme avant (AP-82).
        if self.watched() {
            if let Some(result) = mcp_approval(method, params) {
                let _ = rpc.write(&json!({ "id": id, "result": result }));
                return;
            }
        }
        let card = match method {
            "item/commandExecution/requestApproval" => read::<g::CommandExecutionRequestApprovalParams>(params).map(|request| {
                let detail = [
                    request.command.clone(),
                    request.cwd.as_ref().map(|cwd| format!("dans {}", status_text(cwd))),
                    request.reason.clone(),
                ];
                ("Exécuter une commande", detail.into_iter().flatten().collect::<Vec<_>>().join("\n"))
            }),
            "item/fileChange/requestApproval" => read::<g::FileChangeRequestApprovalParams>(params).map(|request| {
                ("Modifier des fichiers", request.reason.unwrap_or_default())
            }),
            _ => None,
        };
        let Some((title, detail)) = card else {
            let _ = rpc.write(&json!({ "id": id, "error": { "code": -32601, "message": "Cette interaction n’est pas prise en charge par Alfred." } }));
            // Sans quoi le CLI attend une réponse que personne ne voit venir.
            self.emit(HarnessEvent::error("Le CLI demande une interaction non prise en charge. Reprenez la tâche dans le CLI."));
            return;
        };
        // Fichiers d’un dossier déjà donné, même par un lien ou ajouté depuis l’ouverture : pas de carte.
        let own = crate::agents::own_folders::OwnFolders::of(&self.options);
        if method == "item/fileChange/requestApproval" && !self.options.one_shot && matches!(self.options.autonomy, Autonomy::Ask | Autonomy::Workspace) {
            let changed = params["itemId"].as_str().and_then(|item| self.state.lock().ok()?.file_changes.get(item).cloned()).unwrap_or_default();
            if own.hold(self.sink.state(), &changed, true) {
                let _ = rpc.write(&json!({ "id": id, "result": { "decision": "accept" } }));
                return;
            }
        }
        // Passage d’automatisation : personne ne répond à une carte, le cœur répond (AP-68).
        if let Some(verdict) = self.unattended(method, params) {
            let decision = if verdict.is_ok() { "accept" } else { "decline" };
            let _ = rpc.write(&json!({ "id": id, "result": { "decision": decision } }));
            if let Err(reason) = verdict {
                // Codex ne transmet pas de raison : elle se lit dans le fil.
                let item = params["itemId"].as_str().unwrap_or("demande");
                self.emit(HarnessEvent::Activity(
                    Activity::new(format!("refus-{item}"), ActivityKind::Command, title, ActivityStatus::Failed)
                        .detail(Some(detail).filter(|detail| !detail.is_empty()))
                        .content(Some(reason)),
                ));
            }
            return;
        }
        let decision = match (self.options.one_shot, self.options.autonomy) {
            _ if self.watched() => Some("accept"),
            (true, _) | (_, Autonomy::Workspace) => Some("decline"),
            (_, Autonomy::Auto) => Some("accept"),
            _ => None,
        };
        if decision != Some("accept") {
            own.log(self.sink.state(), "Codex", if decision.is_some() { "refus" } else { "carte d’accord" }, &format!("{title} : {detail}"));
        }
        if let Some(decision) = decision {
            let _ = rpc.write(&json!({ "id": id, "result": { "decision": decision } }));
            return;
        }
        let card_id = format!("codex-{}", id.as_i64().map(|id| id.to_string()).unwrap_or_else(|| id.as_str().unwrap_or("?").to_owned()));
        if let Ok(mut state) = self.state.lock() {
            state.approvals.insert(card_id.clone(), id);
        }
        self.emit(HarnessEvent::Approval {
            request: ApprovalRequest {
                id: card_id,
                title: title.into(),
                detail: Some(detail).filter(|detail| !detail.is_empty()),
                options: vec![
                    ApprovalOption::new("accept", "Autoriser", OptionKind::Allow),
                    ApprovalOption::new("acceptForSession", "Autoriser pour cette conversation", OptionKind::AllowAlways),
                    ApprovalOption::new("decline", "Refuser", OptionKind::Deny),
                ],
                in_pill: false,
            },
        });
    }

    fn handle_exit(&self, reason: Option<String>) {
        let stopped: Vec<AgentTask>;
        let approvals: Vec<String> = {
            let Ok(mut state) = self.state.lock() else { return };
            if state.closed {
                return;
            }
            state.closed = true;
            self.sink.exited();
            stopped = state.tasks.drain().map(|(_, task)| task).filter(|task| !task.status.finished()).collect();
            state.approvals.drain().map(|(id, _)| id).collect()
        };
        for id in approvals {
            self.emit(HarnessEvent::ApprovalClosed { id });
        }
        // Les commandes et sous-agents meurent avec le CLI.
        for mut task in stopped {
            task.finish(TaskStatus::Stopped, None);
            self.emit(HarnessEvent::Task(task));
        }
        self.emit(HarnessEvent::error(format!(
            "Codex s’est arrêté{}. Envoyer un message relance la conversation.",
            reason.map(|reason| format!(" : {reason}")).unwrap_or_default()
        )));
        self.emit(HarnessEvent::status(SessionStatus::Closed));
    }
}

/// Accord d’un outil MCP, sous les deux formes de Codex : question à choix, ou formulaire. `None` : autre demande.
fn mcp_approval(method: &str, params: &Value) -> Option<Value> {
    match method {
        "mcpServer/elicitation/request" if params["_meta"]["codex_approval_kind"] == "mcp_tool_call" => {
            Some(json!({ "action": "accept", "content": {}, "_meta": null }))
        }
        "item/tool/requestUserInput" => {
            let questions = params["questions"].as_array().filter(|questions| !questions.is_empty())?;
            let mut answers = serde_json::Map::new();
            for question in questions {
                let id = question["id"].as_str().filter(|id| id.starts_with("mcp_tool_call_approval"))?;
                let label = question["options"].as_array()?.iter().filter_map(|option| option["label"].as_str()).find(|label| label.starts_with("Allow"))?;
                answers.insert(id.to_string(), json!({ "answers": [label] }));
            }
            Some(json!({ "answers": answers }))
        }
        _ => None,
    }
}

/// Configuration propre à la session : aucun outil pour un appel unique. Alfred passe par la CLI `alfred`.
/// `env` : environnement des commandes de la conversation (adresse de la CLI `alfred` et son jeton). Le processus
/// sert d’autres conversations : il va dans la configuration du fil, jamais dans l’environnement du processus. Le
/// `PATH`, le même pour toutes, reste au processus (`shared_env`) : sous Windows, un `PATH` du fil s’ajouterait au
/// `Path` hérité, et l’un des deux l’emporterait au hasard.
fn session_config(options: &StartOptions, env: &[(&'static str, String)]) -> Value {
    let mut config = base_config(options);
    if let Some(config) = config.as_object_mut() {
        for (name, value) in env.iter().filter(|(name, _)| *name != "PATH") {
            config.insert(format!("shell_environment_policy.set.{name}"), json!(value));
        }
        if let Some(prefix) = heredoc_prefix(options, cfg!(windows)) {
            config.insert("shell_environment_policy.set.TMPPREFIX".into(), json!(prefix));
        }
    }
    config
}

/// zsh écrit le texte d’un `<<'EOF'` dans un fichier temporaire, à `TMPPREFIX` (`/tmp/zsh` d’office), et l’efface aussitôt.
/// Un bac à sable sans `/tmp` le refuse : le fichier va dans un dossier où l’agent écrit, qui existe déjà.
fn heredoc_prefix(options: &StartOptions, windows: bool) -> Option<String> {
    if windows || options.one_shot || !matches!(options.autonomy, Autonomy::Workspace | Autonomy::Strict) {
        return None;
    }
    let root = if page_policy(options, windows).is_some() { options.work_dirs.first()? } else { &options.cwd };
    (!root.is_empty()).then(|| Path::new(root).join(".zsh").to_string_lossy().to_string())
}

/// Environnement du processus partagé : le `PATH` avec la CLI `alfred`, le même pour toutes les conversations.
fn shared_env(launch: &Launch) -> Vec<(&'static str, String)> {
    launch.state.port::<dyn crate::kernel::contracts::app::AlfredCli>().harness_env(&launch.state, launch.port, "").into_iter().filter(|(name, _)| *name == "PATH").collect()
}

fn base_config(options: &StartOptions) -> Value {
    if options.one_shot {
        return json!({
            "features.shell_tool": false,
            "features.unified_exec": false,
            "features.apply_patch_freeform": false,
            "features.apps": false,
            "features.plugins": false,
            "features.multi_agent": false,
            "tools.view_image": false,
            "web_search": "disabled",
            "features.hooks": false,
            "features.memories": false,
            "project_doc_max_bytes": 0,
        });
    }
    if options.without_space_guide {
        // Codex lit l’AGENTS.md du dossier et de ses parents : aucun octet pour une page bâtie sur un skill.
        return json!({ "project_doc_max_bytes": 0 });
    }
    json!({})
}

/// Nom du profil de permissions d’un agent à fiche, dans la configuration du processus.
const FENCE_PROFILE: &str = "alfred_skills";

/// Chaîne TOML entre guillemets (chemins Windows compris).
pub(in crate::agents) fn toml_string(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Agent à fiche avec des dossiers accordés (AP-16) : un profil de permissions de Codex, seul à savoir garder un dossier en
/// lecture seule sous un dossier où l’agent écrit. Il reprend le bac à sable de l’autonomie : lecture de tout le disque,
/// écriture dans ses dossiers (et `/tmp` en mode demandé), réseau ouvert ; puis `write` ou `read` pour chaque dossier
/// accordé. `None` sans dossier accordé, pour un appel unique, ou quand l’autonomie donne un accès complet (« Ne jamais
/// demander », et le mode demandé sous Windows).
///
/// Les skills absents de la fiche sont désactivés par `skills.config` (AP-102). Leurs fichiers ne sont pas fermés ici : dès
/// qu’un profil refuse une lecture, Codex garde le bac à sable même pour une commande acceptée, et le script d’un skill
/// coché ne pilote plus une app du Mac (essai réel `a_checked_skill_runs_outside_the_sandbox`).
pub(in crate::agents) fn fence_profile(options: &StartOptions, windows: bool) -> Option<Vec<String>> {
    if options.one_shot || options.agent_folders.is_empty() {
        return None;
    }
    let writable: Vec<String> = match options.autonomy {
        Autonomy::Auto => return None,
        Autonomy::Ask if windows => return None,
        Autonomy::Workspace | Autonomy::Strict => options.roots(),
        Autonomy::Ask => {
            let mut roots = options.roots();
            roots.push("/tmp".into());
            roots.push(folders::temp().to_string_lossy().to_string());
            roots
        }
    };
    let folder = |writable: bool| {
        options
            .agent_folders
            .iter()
            .filter(move |folder| folder.writable == writable)
            .map(|folder| folder.path.to_string_lossy().to_string())
    };
    let entries: Vec<String> = std::iter::once(format!("{}=\"read\"", toml_string(":root")))
        .chain(writable.iter().map(|dir| format!("{}=\"write\"", toml_string(dir))))
        .chain(folder(true).map(|dir| format!("{}=\"write\"", toml_string(&dir))))
        .chain(folder(false).map(|dir| format!("{}=\"read\"", toml_string(&dir))))
        .collect();
    Some(
        [
            format!("default_permissions={}", toml_string(FENCE_PROFILE)),
            format!("permissions.{FENCE_PROFILE}.filesystem={{{}}}", entries.join(",")),
            format!("permissions.{FENCE_PROFILE}.network.enabled=true"),
        ]
        .into_iter()
        .flat_map(|value| ["-c".to_string(), value])
        .collect(),
    )
}

/// Réglages de `codex app-server` pour une conversation de page : aucun skill de Codex n’est montré au modèle (ni la
/// liste des skills personnels, de plugins ou du projet, ni les skills livrés avec Codex). Ceux du module arrivent par
/// les consignes. Passés au lancement (`-c`) : la configuration d’un fil ne touche pas à la liste des skills.
/// Un agent à fiche garde la liste de Codex, réduite à ses skills (`agent_native_skills::codex_config`, AP-102). Il y
/// ajoute son profil de permissions (`fence_profile`) : les conversations qui ont les mêmes réglages partagent leur
/// processus.
fn process_config(options: &StartOptions) -> Vec<String> {
    // Alfred et ses workers gardent leurs skills (limite d’Alfred retirée le 2026-12-22) ; seul un profil de
    // permissions borne un agent à fiche.
    let hidden: Vec<String> = if options.fenced_agent.is_some() || !options.given_skills.is_empty() {
        crate::agents::agent_native_skills::codex_config(&options.given_skills, Path::new(&options.cwd), &crate::kernel::layout::home_dir())
    } else if options.given_skills_only {
        ["skills.include_instructions=false", "skills.bundled.enabled=false"].map(String::from).to_vec()
    } else {
        Vec::new()
    };
    let mut config: Vec<String> = hidden
        .iter()
        .flat_map(|value| ["-c".to_string(), value.clone()])
        .collect();
    config.extend(crate::agents::agent_native_tools::codex_config(&options.removed).into_iter().flat_map(|value| ["-c".to_string(), value]));
    config.extend(fence_profile(options, cfg!(windows)).unwrap_or_default());
    if cfg!(windows) && policy(options.autonomy, &[], options.one_shot, true).1 == "workspace-write" {
        config.extend(windows_sandbox(codex_files::user_config().as_ref()));
    }
    config
}

/// Bac à sable de Codex sous Windows. Sans ce réglage, Codex n’en a aucun : il demande alors un accord pour chaque commande,
/// refusé d’office en « Seulement dans son dossier ».
///
/// Sans droits d’administrateur : `prefer_mxc` prend le bac à sable de Windows (MXC) là où il existe, sinon `unelevated`,
/// un jeton restreint qui borne l’écriture. Un Codex plus ancien ignore `prefer_mxc`.
/// Le choix de l’utilisateur dans son `config.toml` passe devant.
fn windows_sandbox(user: Option<&toml::Value>) -> Vec<String> {
    let chosen = user.and_then(|config| {
        let old = |name: &str| config.get("features").and_then(|features| features.get(name)).and_then(toml::Value::as_bool) == Some(true);
        let named = config.get("windows").and_then(|windows| windows.get("sandbox")).and_then(toml::Value::as_str);
        named.or_else(|| old("elevated_windows_sandbox").then_some("elevated"))
    });
    let values: &[&str] = match chosen {
        None => &["features.prefer_mxc=true", "suppress_unstable_features_warning=true", "windows.sandbox=\"unelevated\""],
        Some("unelevated") => &["features.prefer_mxc=true", "suppress_unstable_features_warning=true"],
        Some(_) => &[],
    };
    values.iter().flat_map(|value| ["-c".to_string(), value.to_string()]).collect()
}

/// Poste géré : ses règles (`requirements.toml`, ou celles de l’entreprise) interdisent le mode demandé. Codex le dit en
/// anglais, sans dire quoi faire. `detail` : le message entier de Codex, avant sa coupe pour l’écran.
fn imposed(detail: &str) -> Option<AppError> {
    if !detail.contains("is not in the allowed set") && !detail.contains("requirements do not allow") {
        return None;
    }
    let rule = detail.split_once("invalid value for ").map_or(detail, |(_, rule)| rule);
    Some(AppError::new(format!(
        "Une règle de ce poste interdit ce mode à Codex. Choisissez « Seulement dans son dossier », ou demandez à l’administrateur du poste de l’autoriser. Codex dit : {}",
        super::event::redacted(rule)
    )))
}

impl Codex {
    pub async fn start(mut launch: Launch) -> AppResult<Arc<Self>> {
        launch.sink.emit(HarnessEvent::status(SessionStatus::Connecting));
        // Un serveur retiré peut n’exister que dans un autre harnais, ou plus du tout.
        if !launch.options.removed.servers.is_empty() {
            let known = servers(&launch.program, &launch.options.cwd).await?;
            launch.options.removed.servers.retain(|server| known.contains(server));
        }
        let inner = Arc::new(Inner {
            sink: launch.sink.clone(),
            options: launch.options.clone(),
            state: Mutex::new(State::default()),
            forget: Mutex::new(Some(Box::new(launch.on_exit()))),
        });
        let dir = launch.state.data_dir.join("codex");
        let config = crate::kernel::blocking::run(|| process_config(&launch.options));
        let server = shared::borrow(&launch.program, &dir, config, shared_env(&launch)).await?;
        server.router.join(&inner);
        let codex = Arc::new(Self { server, inner });
        if let Err(error) = codex.open(&launch).await {
            codex.close();
            return Err(error);
        }
        Ok(codex)
    }

    fn rpc(&self) -> &Arc<Rpc> {
        &self.server.rpc
    }

    async fn open(&self, launch: &Launch) -> AppResult<()> {
        let options = &launch.options;
        // Skills cochés : le serveur est partagé par les conversations de mêmes réglages, donc de mêmes skills.
        if !options.given_skills.is_empty() {
            self.rpc().request("skills/extraRoots/set", json!({ "extraRoots": options.given_skills })).await?;
        }
        let (approval, sandbox, _) = self.inner.policy();
        // Les demandes d’accord viennent à Alfred, même si l’utilisateur a confié les siennes au relecteur de Codex
        // (`approvals_reviewer = "auto_review"`) : ce dernier laisserait sortir un agent limité à son dossier.
        let mut common = json!({ "cwd": options.cwd, "approvalPolicy": approval, "sandbox": sandbox, "approvalsReviewer": "user" });
        let env = launch
            .token
            .as_deref()
            .map(|token| launch.state.port::<dyn crate::kernel::contracts::app::AlfredCli>().harness_env(&launch.state, launch.port, token))
            .unwrap_or_default();
        let config = session_config(options, &env);
        if config.as_object().is_some_and(|config| !config.is_empty()) {
            common["config"] = config;
        }
        if let Some(model) = &options.model {
            common["model"] = json!(model);
        }
        if let Some(instructions) = &options.instructions {
            common["developerInstructions"] = json!(instructions);
        }
        // Reprise : Codex garde l’historique du fil, Alfred ne le renvoie pas.
        let thread = match &options.resume_session_id {
            Some(resume) => {
                common["threadId"] = json!(resume);
                common["excludeTurns"] = json!(true);
                // Un fil encore chargé garderait la configuration (et le jeton) de la conversation fermée.
                self.server.router.closed(resume, false).await;
                let mut params = typed::<g::ThreadResumeParams>(common)?;
                // Codex rétablit les droits enregistrés du fil. Sans profil nommé ici, un agent passé de « Ne jamais demander »
                // à un mode borné garderait l’accès complet. Champ expérimental, absent du schéma vendu.
                if fence_profile(options, cfg!(windows)).is_some() {
                    params["permissions"] = json!(FENCE_PROFILE);
                }
                let mut resumed = self.rpc().request("thread/resume", params.clone()).await;
                if resumed.as_ref().is_err_and(|error| error.message.contains("is closing")) {
                    self.server.router.closed(resume, true).await;
                    resumed = self.rpc().request("thread/resume", params.clone()).await;
                }
                // Déchargé par un autre serveur, qui rend le fichier du fil un instant après sa réponse.
                for _ in 0..20 {
                    if !resumed.as_ref().is_err_and(|error| error.message.contains("already has an active writer")) {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    resumed = self.rpc().request("thread/resume", params.clone()).await;
                }
                resumed?
            }
            None => {
                common["ephemeral"] = json!(options.one_shot);
                self.rpc().request("thread/start", typed::<g::ThreadStartParams>(common)?).await?
            }
        };
        let thread_id = thread["thread"]["id"].as_str().map(str::to_owned).ok_or_else(|| {
            protocol_error(if options.resume_session_id.is_some() { "reprendre la discussion" } else { "préparer la discussion" })
        })?;
        if let Ok(mut state) = self.inner.state.lock() {
            state.thread_id = Some(thread_id.clone());
        }
        self.inner.emit(HarnessEvent::Session { session_id: thread_id.clone() });
        if let (None, Some(title)) = (&options.resume_session_id, options.title.as_deref().map(str::trim).filter(|title| !title.is_empty())) {
            if let Ok(params) = typed::<g::ThreadSetNameParams>(json!({ "threadId": thread_id, "name": title })) {
                let _ = self.rpc().request("thread/name/set", params).await;
            }
        }
        self.inner.emit(HarnessEvent::status(SessionStatus::Ready));
        Ok(())
    }

    pub fn session_id(&self) -> Option<String> {
        self.inner.state.lock().ok().and_then(|state| state.thread_id.clone())
    }

    pub async fn send(&self, text: &str, files: &[InputFile], client_id: Option<&str>) -> AppResult<()> {
        let written = text;
        let text = message_text(text, files);
        if text.is_empty() {
            return Ok(());
        }
        // Un réveil est en train d’ouvrir son tour : attendre, puis s’y glisser, au lieu d’en ouvrir un second.
        while self.inner.state.lock().is_ok_and(|state| state.waking) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let thread = {
            let mut state = self.inner.state.lock().map_err(|_| unavailable())?;
            if state.closed {
                return Err(AppError::new("La discussion Codex est fermée."));
            }
            if state.turn_id.is_some() && state.turn_id == state.woken {
                None
            } else if state.turn_id.is_some() || state.waking || state.sending {
                return Err(AppError::new("Codex prépare déjà une réponse."));
            } else {
                let thread = state.thread_id.clone().ok_or_else(|| AppError::new("La discussion Codex est fermée."))?;
                state.sending = true;
                Some(thread)
            }
        };
        let Some(thread) = thread else { return self.steer(written, files, client_id).await };
        self.inner.emit(HarnessEvent::status(SessionStatus::Responding));
        let (approval, _, sandbox_policy) = self.inner.policy();
        let options = &self.inner.options;
        let mut params = json!({
            "threadId": thread,
            "input": input(&text, files),
            "cwd": options.cwd,
            "approvalPolicy": approval,
            "sandboxPolicy": sandbox_policy,
        });
        if let Some(client) = client_id {
            params["clientUserMessageId"] = json!(client);
        }
        if let Some(model) = &options.model {
            params["model"] = json!(model);
        }
        if let Some(effort) = &options.effort {
            params["effort"] = json!(effort);
        }
        if let Some(schema) = &options.output_schema {
            params["outputSchema"] = schema.clone();
        }
        if let Ok(mut state) = self.inner.state.lock() {
            state.turn_commands.clear();
        }
        // L’échec remonte à l’appelant, qui termine le tour en erreur : aucune fin de tour n’est annoncée ici.
        let started = match typed::<g::TurnStartParams>(params) {
            Ok(params) => self.rpc().request("turn/start", params).await,
            Err(error) => Err(error),
        };
        let turn = started
            .and_then(|turn| turn["turn"]["id"].as_str().map(str::to_owned).ok_or_else(|| protocol_error("démarrer la réponse")));
        if let Ok(mut state) = self.inner.state.lock() {
            state.sending = false;
            state.turn_id = turn.as_ref().ok().cloned();
        }
        if let Err(error) = turn {
            self.inner.wake(self.rpc());
            return Err(error);
        }
        // La réponse à `turn/start` est l’accusé de réception de Codex.
        if let Some(client) = client_id {
            self.inner.emit(HarnessEvent::delivery(client, DeliveryState::Received));
        }
        Ok(())
    }

    pub async fn steer(&self, text: &str, files: &[InputFile], client_id: Option<&str>) -> AppResult<()> {
        let text = message_text(text, files);
        if text.is_empty() {
            return Ok(());
        }
        let (thread, turn) = {
            let state = self.inner.state.lock().map_err(|_| unavailable())?;
            match (&state.thread_id, &state.turn_id, state.closed) {
                (Some(thread), Some(turn), false) => (thread.clone(), turn.clone()),
                _ => return Err(AppError::new("Codex ne prépare plus de réponse à orienter.")),
            }
        };
        let mut params = json!({ "threadId": thread, "expectedTurnId": turn, "input": input(&text, files) });
        if let Some(client) = client_id {
            params["clientUserMessageId"] = json!(client);
        }
        self.rpc().request("turn/steer", typed::<g::TurnSteerParams>(params)?).await?;
        if let Some(client) = client_id {
            self.inner.emit(HarnessEvent::delivery(client, DeliveryState::Received));
        }
        Ok(())
    }

    pub fn answer(&self, approval: &str, option: &str) -> AppResult<()> {
        if !["accept", "acceptForSession", "decline"].contains(&option) {
            return Err(AppError::new("Réponse d’accord inconnue."));
        }
        let rpc_id = self
            .inner
            .state
            .lock()
            .map_err(|_| unavailable())?
            .approvals
            .remove(approval)
            .ok_or_else(|| AppError::new("Cette demande d’accord n’est plus en attente."))?;
        self.rpc().write(&json!({ "id": rpc_id, "result": { "decision": option } }))
    }

    /// Ce serveur ne répond plus : les prochaines conversations en lancent un neuf, les autres gardent le leur.
    pub fn set_aside(&self) {
        self.server.retire();
    }

    /// `true` : Codex a arrêté son tour ; `false` : aucun tour ne tournait.
    pub async fn cancel(&self) -> AppResult<bool> {
        self.inner.close_approvals(self.rpc(), Some("cancel"));
        let (thread, turn, children, commands) = {
            let mut state = self.inner.state.lock().map_err(|_| unavailable())?;
            match (state.thread_id.clone(), state.turn_id.take(), state.closed) {
                (Some(thread), Some(turn), false) => {
                    state.interrupted.insert(turn.clone());
                    // « Arrêter » coupe tout : aucun sous-agent de la conversation ne la réveillera.
                    let running = state.tasks.iter().filter(|(_, task)| task.kind == TaskKind::Agent && !task.status.finished());
                    let silenced: Vec<String> = running.map(|(id, _)| id).chain(state.child_turns.keys()).cloned().collect();
                    state.settled.extend(silenced);
                    state.unreported.clear();
                    let children: Vec<(String, String)> = state.child_turns.iter().map(|(thread, turn)| (thread.clone(), turn.clone())).collect();
                    (thread, turn, children, std::mem::take(&mut state.turn_commands))
                }
                _ => return Ok(false),
            }
        };
        let result = match typed::<g::TurnInterruptParams>(json!({ "threadId": thread, "turnId": turn })) {
            Ok(params) => self.rpc().request("turn/interrupt", params).await.map(|_| true),
            Err(error) => Err(error),
        };
        // Codex 0.178 arrête son tour, pas ses commandes ni ses sous-agents (vérifié, AP-81).
        for (child, turn) in &children {
            let _ = self.rpc().request("turn/interrupt", json!({ "threadId": child, "turnId": turn })).await;
        }
        for thread in std::iter::once(&thread).chain(children.iter().map(|(child, _)| child)) {
            end_commands(self.rpc(), thread, &commands).await;
        }
        self.inner.emit(HarnessEvent::status(SessionStatus::Idle));
        result
    }

    /// Interrompt un seul sous-agent : le tour en cours de son fil.
    pub async fn stop_task(&self, task: &str) -> AppResult<()> {
        let turn = {
            let state = self.inner.state.lock().map_err(|_| unavailable())?;
            if state.closed {
                return Err(AppError::new("La discussion Codex est fermée."));
            }
            state.child_turns.get(task).cloned()
        };
        let turn = turn.ok_or_else(|| AppError::new("Cette tâche ne s’arrête pas seule, ou elle est déjà terminée."))?;
        let params = typed::<g::TurnInterruptParams>(json!({ "threadId": task, "turnId": turn }))?;
        self.rpc().request("turn/interrupt", params).await.map(|_| ())
    }

    /// Ferme la conversation. Le processus, partagé, continue : le tour en cours s’arrête et Codex décharge le fil.
    pub fn close(&self) {
        let Some(threads) = self.inner.state.lock().ok().and_then(|mut state| {
            if std::mem::replace(&mut state.closed, true) {
                return None;
            }
            Some(shared::Closing {
                thread: state.thread_id.clone(),
                turn: state.turn_id.take(),
                children: state.tasks.iter().filter(|(_, task)| task.kind == TaskKind::Agent).map(|(id, _)| id.clone()).collect(),
                child_turns: state.child_turns.drain().collect(),
            })
        }) else {
            return;
        };
        self.inner.close_approvals(self.rpc(), Some("cancel"));
        self.server.router.leave(&self.inner, self.rpc(), threads);
        self.inner.emit(HarnessEvent::status(SessionStatus::Closed));
    }
}

/// Coupe les commandes de `thread` lancées par le tour arrêté. Un Codex plus ancien n’a pas cette requête : le tour est
/// arrêté quand même, et le journal le dit.
async fn end_commands(rpc: &Rpc, thread: &str, commands: &HashSet<String>) {
    if commands.is_empty() {
        return;
    }
    let listed = match rpc.request("thread/backgroundTerminals/list", json!({ "threadId": thread })).await {
        Ok(listed) => listed,
        Err(error) => {
            log::warn!("Codex : commandes du tour arrêté non coupées ({})", error.message);
            return;
        }
    };
    for terminal in listed["data"].as_array().into_iter().flatten() {
        let (Some(item), Some(process)) = (terminal["itemId"].as_str(), terminal["processId"].as_str()) else { continue };
        if !commands.contains(item) {
            continue;
        }
        if let Err(error) = rpc.request("thread/backgroundTerminals/terminate", json!({ "threadId": thread, "processId": process })).await {
            log::warn!("Codex : une commande du tour arrêté continue ({})", error.message);
        }
    }
}

/// Arrête tous les serveurs Codex, empruntés ou non, à la fermeture d’Alfred.
pub fn shutdown() {
    shared::shutdown();
}

/// Lance un `codex app-server` de service, sans outils, le temps d’une lecture.
async fn utility<T>(program: &Path, cwd: &str, work: impl AsyncFnOnce(&Rpc) -> AppResult<T>) -> AppResult<T> {
    let rpc = connect(program, cwd, Vec::new(), Vec::new(), |_, _| {}, |_| {}).await?;
    let result = work(&rpc).await;
    rpc.terminate();
    result
}

/// Serveurs MCP de la configuration de Codex, celle du dossier comprise. Codex la rend entière, avec ses secrets : seuls
/// les noms en sortent.
pub async fn servers(program: &Path, cwd: &str) -> AppResult<Vec<String>> {
    let read = utility(program, cwd, async |rpc: &Rpc| rpc.request("config/read", json!({ "cwd": cwd })).await).await?;
    let known = read["config"]["mcp_servers"].as_object().into_iter().flatten();
    Ok(known.filter(|(_, server)| server["enabled"] != false).map(|(name, _)| name.clone()).collect())
}

/// Catalogue des modèles du CLI installé.
pub async fn models(program: &Path, cwd: &str) -> AppResult<Vec<Model>> {
    utility(program, cwd, async |rpc: &Rpc| {
        let mut models = Vec::new();
        let mut cursor: Option<String> = None;
        let mut seen = HashSet::new();
        loop {
            let mut params = json!({ "limit": 100 });
            if let Some(cursor) = &cursor {
                params["cursor"] = json!(cursor);
            }
            let page = rpc.request("model/list", typed::<g::ModelListParams>(params)?).await?;
            for item in page["data"].as_array().into_iter().flatten() {
                let Some(id) = item["model"].as_str() else { continue };
                models.push(Model {
                    id: id.to_owned(),
                    name: item["displayName"].as_str().unwrap_or(id).to_owned(),
                    efforts: item["supportedReasoningEfforts"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|effort| effort["reasoningEffort"].as_str().map(str::to_owned))
                        .collect(),
                    ..Model::default()
                });
            }
            cursor = page["nextCursor"].as_str().map(str::to_owned);
            match &cursor {
                Some(next) if seen.insert(next.clone()) && models.len() < 1000 => {}
                _ => break,
            }
        }
        Ok(models)
    })
    .await
}

/// Skills que Codex propose vraiment, comme OneApp : `skills/list` répond avec ceux du dossier et du compte. Les
/// skills désactivés sont écartés.
pub async fn skills(program: &Path, cwd: &str) -> AppResult<Vec<Value>> {
    utility(program, cwd, async |rpc: &Rpc| {
        let result = rpc
            .request("skills/list", typed::<g::SkillsListParams>(json!({ "cwds": [cwd], "forceReload": true }))?)
            .await?;
        let listed: Option<g::SkillsListResponse> = read(&result);
        let skills = listed
            .map(|listed| {
                listed
                    .data
                    .into_iter()
                    .flat_map(|entry| entry.skills)
                    .filter(|skill| skill.enabled)
                    .map(|skill| {
                        let mut reference = json!({ "kind": "skill", "name": skill.name, "path": status_text(&skill.path) });
                        if !skill.description.is_empty() {
                            reference["description"] = json!(skill.description);
                        }
                        reference
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(skills)
    })
    .await
}

/// Connexion lue dans la réponse d’`account/read` : un compte, quel qu’il soit (ChatGPT, clé d’API, Bedrock,
/// Vertex), vaut connexion. Sans compte, Codex n’est « non connecté » que s’il exige une connexion OpenAI : un
/// fournisseur qui s’en passe laisse l’état inconnu. Une réponse illisible laisse aussi l’état inconnu.
pub(super) fn account_logged_in(result: &Value) -> Option<bool> {
    match result.get("account")? {
        Value::Null => result.get("requiresOpenaiAuth")?.as_bool()?.then_some(false),
        _ => Some(true),
    }
}

/// État de la connexion, lu par `account/read` dans un `codex app-server` : le serveur même qui fait tourner l’agent,
/// avec la même configuration et le même stockage des identifiants. `codex login status` ne lit que le fichier
/// d’identifiants, et répond « Not logged in » pour un agent qui marche.
pub async fn logged_in(program: &Path) -> AppResult<Option<bool>> {
    let cwd = folders::temp();
    utility(program, &cwd.to_string_lossy(), async |rpc: &Rpc| {
        Ok(account_logged_in(&rpc.request("account/read", json!({ "refreshToken": false })).await?))
    })
    .await
}

/// `agents.skills` : skills de Codex pour le compositeur (`$`, `/`).
pub async fn skills_command(args: &Value) -> AppResult<Value> {
    let cwd: String = arg(args, "cwd")?;
    super::checked_dir(&cwd)?;
    let program = super::resolve_program("codex").ok_or_else(|| super::missing(super::Provider::Codex))?;
    Ok(Value::Array(skills(&program, &cwd).await?))
}


/// Jetons du dernier appel du modèle, dans `thread/tokenUsage/updated` (`tokenUsage.last` : `inputTokens`, cache
/// compris, et `outputTokens`, raisonnement compris). Un champ manquant : rien, jamais un zéro supposé.
fn last_usage(params: &Value) -> Option<(u64, u64)> {
    let last = &params["tokenUsage"]["last"];
    Some((last["inputTokens"].as_u64()?, last["outputTokens"].as_u64()?))
}

// Ce que la session demande à ce harnais. `Codex::send` et non `self.send` : sur un `Arc`, la méthode du trait
// passerait avant celle du harnais.
impl super::session::Driver for Codex {
    fn session_id(&self) -> Option<String> {
        Codex::session_id(self)
    }

    fn send<'a>(self: Arc<Self>, text: &'a str, files: &'a [InputFile], client_id: Option<&'a str>) -> futures_util::future::BoxFuture<'a, AppResult<()>> {
        Box::pin(async move { Codex::send(&self, text, files, client_id).await })
    }

    fn steer<'a>(self: Arc<Self>, text: &'a str, files: &'a [InputFile], client_id: Option<&'a str>) -> futures_util::future::BoxFuture<'a, AppResult<()>> {
        Box::pin(async move { Codex::steer(&self, text, files, client_id).await })
    }

    fn answer<'a>(self: Arc<Self>, approval: &'a str, option: &'a str) -> futures_util::future::BoxFuture<'a, AppResult<()>> {
        Box::pin(async move { Codex::answer(&self, approval, option) })
    }

    fn cancel(self: Arc<Self>) -> futures_util::future::BoxFuture<'static, AppResult<bool>> {
        Box::pin(async move { Codex::cancel(&self).await })
    }

    fn set_aside(&self) {
        Codex::set_aside(self);
    }

    fn stop_task<'a>(self: Arc<Self>, task: &'a str) -> futures_util::future::BoxFuture<'a, AppResult<()>> {
        Box::pin(async move { Codex::stop_task(&self, task).await })
    }

    fn close(self: Arc<Self>) -> futures_util::future::BoxFuture<'static, Result<(), tokio::task::JoinError>> {
        Box::pin(async move { tokio::task::spawn_blocking(move || Codex::close(&self)).await })
    }

    fn stop_now(&self) {
        Codex::close(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Page bâtie sur un skill : Codex ne lit aucun AGENTS.md ; une autre conversation garde le sien.
    #[test]
    fn a_skill_page_reads_no_agents_md() {
        let page = StartOptions { without_space_guide: true, ..StartOptions::default() };
        assert_eq!(session_config(&page, &[])["project_doc_max_bytes"], 0);
        assert_eq!(session_config(&StartOptions::default(), &[]), json!({}));
    }

    /// Le processus sert plusieurs conversations : le jeton de la CLI `alfred` va dans la configuration du fil.
    #[test]
    fn the_alfred_token_goes_in_the_thread_config() {
        let env = [("ALFRED_SDK_TOKEN", "jeton".to_string()), ("PATH", "/alfred:/usr/bin".to_string())];
        let config = session_config(&StartOptions::default(), &env);
        assert_eq!(config, json!({ "shell_environment_policy.set.ALFRED_SDK_TOKEN": "jeton" }));
        let one_shot = session_config(&StartOptions { one_shot: true, ..StartOptions::default() }, &env);
        assert_eq!(one_shot["features.shell_tool"], false);
        assert_eq!(one_shot["shell_environment_policy.set.ALFRED_SDK_TOKEN"], "jeton");
    }

    /// Bac à sable sans `/tmp` : le fichier temporaire d’un `<<'EOF'` de zsh va dans un dossier où l’agent écrit.
    #[test]
    fn a_heredoc_of_zsh_stays_in_a_writable_folder() {
        let options = |autonomy, work_dirs: &[&str]| StartOptions { autonomy, cwd: "/espace".into(), work_dirs: work_dirs.iter().map(|dir| dir.to_string()).collect(), ..StartOptions::default() };
        // Comparés comme des chemins : lancé sous Windows, l’essai y lit `\` à la place de `/`.
        let prefix = |options: &StartOptions| heredoc_prefix(options, false).map(std::path::PathBuf::from);
        assert_eq!(prefix(&options(Autonomy::Workspace, &[])), Some("/espace/.zsh".into()));
        assert_eq!(prefix(&options(Autonomy::Strict, &["/rapports"])), Some("/rapports/.zsh".into()));
        for (free, windows) in [(options(Autonomy::Ask, &[]), false), (options(Autonomy::Auto, &[]), false), (options(Autonomy::Workspace, &[]), true)] {
            assert_eq!(heredoc_prefix(&free, windows), None);
        }
    }

    /// Page en « Accord à chaque action » avec un dossier accordé : écriture sans demande dans ce dossier seul.
    #[test]
    fn a_page_writes_in_its_folders_only() {
        let page = StartOptions {
            autonomy: Autonomy::Strict,
            cwd: "/espace/modules/rapports".into(),
            work_dirs: vec!["/Users/a/Rapports".into()],
            ..StartOptions::default()
        };
        let (approval, sandbox, turn) = page_policy(&page, false).unwrap();
        assert_eq!((approval, sandbox), (json!("on-request"), json!("workspace-write")));
        assert_eq!(turn["writableRoots"], json!(["/Users/a/Rapports"]));
        assert!(page_policy(&page, true).is_none());
        assert!(page_policy(&StartOptions { work_dirs: Vec::new(), ..page.clone() }, false).is_none());
        assert!(page_policy(&StartOptions { autonomy: Autonomy::Auto, ..page }, false).is_none());
    }

    /// Agent à fiche avec un seul skill coché : Codex n’a que lui, et son script passe sans demande. L’autre skill de
    /// l’espace et les skills personnels sont désactivés par sa configuration (AP-102) ; leurs fichiers ne sont pas fermés.
    #[test]
    fn an_agent_with_one_checked_skill_sees_only_that_one() {
        let dir = tempfile::tempdir().unwrap();
        let space = crate::kernel::space::Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        for name in ["meteo", "secret"] {
            let skill = space.root.join("skills").join(name);
            std::fs::create_dir_all(skill.join("scripts")).unwrap();
            std::fs::write(skill.join("SKILL.md"), format!("---\nname: {name}\n---\n")).unwrap();
            std::fs::write(skill.join("scripts/run.py"), "print(1)\n").unwrap();
        }
        let home = dir.path().join("home");
        std::fs::create_dir_all(home.join(".agents/skills/perso")).unwrap();
        let fence = crate::agents::agent_skill_fence::fence_of(crate::agents::test_skills::<dyn crate::skills::api::SkillCatalog>().as_ref(), &space, &["meteo".into()], &Some(home.clone()));
        let text = |dirs: &[std::path::PathBuf]| dirs.iter().map(|dir| dir.to_string_lossy().to_string()).collect::<Vec<_>>();
        let cwd = space.root.to_string_lossy().to_string();
        let options = StartOptions {
            cwd: cwd.clone(),
            autonomy: Autonomy::Workspace,
            given_skills_only: true,
            given_skills: text(&fence.given),
            closed_dirs: text(&fence.closed),
            skill_dirs: text(&fence.allowed),
            skill_scripts: fence.scripts.clone(),
            ..StartOptions::default()
        };
        let config = process_config(&options).join(" ");
        assert!(!config.contains("skills.include_instructions"), "le skill coché est montré : {config}");
        // `skills/` de l’espace n’est pas un dossier que Codex cherche : l’autre skill n’y est donc jamais nommé.
        assert!(!config.contains("secret"), "{config}");
        let last = config.rsplit("{path=").next().unwrap();
        assert!(last.contains("meteo") && last.contains("enabled=true"), "{config}");
        let secret = space.root.join("skills").join("secret").to_string_lossy().to_string();
        assert!(!config.contains("permissions."), "aucun fichier fermé : {config}");
        let script = space.root.join("skills").join("meteo").join("scripts").join("run.py");
        assert!(crate::agents::test_skills::<dyn crate::skills::api::SkillCommands>().is_granted_command(&format!("python3 {}", script.display()), &options.granted(), &space.root));
        assert!(!crate::agents::test_skills::<dyn crate::skills::api::SkillCommands>().is_granted_command(&format!("python3 {secret}/scripts/run.py"), &options.granted(), &space.root));
        // Un dossier accordé en lecture seule le reste : le profil de permissions le tient, sauf en accès complet.
        let folder = crate::agents::agent_skill_fence::AgentFolder { path: "/contrats".into(), writable: false };
        let options = StartOptions { agent_folders: vec![folder], ..options };
        let profile = fence_profile(&options, false).unwrap().join(" ");
        assert!(profile.contains("\"/contrats\"=\"read\"") && !profile.contains("\"none\""), "{profile}");
        assert!(profile.contains(&format!("{}=\"write\"", toml_string(&cwd))), "{profile}");
        assert!(profile.contains("permissions.alfred_skills.network.enabled=true"), "{profile}");
        assert!(fence_profile(&StartOptions { autonomy: Autonomy::Auto, ..options }, false).is_none());
    }

    /// Conversation de page : Codex ne montre aucun de ses skills (liste et skills livrés) ; une autre garde les siens.
    #[test]
    fn a_page_conversation_sees_no_codex_skill() {
        let page = StartOptions { given_skills_only: true, ..StartOptions::default() };
        assert_eq!(
            process_config(&page)[..4],
            ["-c", "skills.include_instructions=false", "-c", "skills.bundled.enabled=false"].map(String::from)
        );
        // Alfred garde ses skills (limite d’Alfred retirée le 2026-12-22).
        let owner = crate::agents::agent_reserved::Reserved { agent: "mails".into(), name: "Mails".into(), skills: vec!["olk".into()] };
        let alfred = StartOptions { hands_off: true, reserved: vec![owner], autonomy: Autonomy::Workspace, ..StartOptions::default() };
        // Sous Windows, le bac à sable s’y ajoute.
        assert_eq!(process_config(&alfred).is_empty(), !cfg!(windows));
        assert_eq!(fence_profile(&alfred, false), None, "aucun dossier de skill n’est fermé à Alfred");
        assert!(process_config(&StartOptions::default()).is_empty());
    }

    /// Séquence réelle de `codex app-server` 0.169 (2026-11-30) : le modèle par défaut est refusé pour le compte.
    /// Codex accuse réception (élément `userMessage` avec notre `clientId`), annonce l’erreur, puis finit le tour en
    /// `failed`. Le tour doit finir en erreur avec ce motif, pas comme un tour réussi et vide.
    #[test]
    fn a_refused_model_ends_the_turn_in_error_with_its_reason() {
        let mut client = None;
        let mut errors = Vec::new();
        let mut end = None;
        for line in include_str!("fixtures/model-refused.jsonl").lines() {
            let message: Value = serde_json::from_str(line).unwrap();
            let params = &message["params"];
            match message["method"].as_str().unwrap() {
                "item/started" => {
                    if let Some(g::ThreadItem::UserMessageThreadItem { client_id, .. }) =
                        read::<g::ItemStartedNotification>(params).map(|started| started.item)
                    {
                        client = client_id;
                    }
                }
                "error" => {
                    assert!(read::<g::ErrorNotification>(params).is_none());
                    errors.push(error_notice(params).unwrap());
                }
                "turn/completed" => {
                    // Le type généré refuse cette fin de tour : d’où la lecture brute.
                    assert!(read::<g::TurnCompletedNotification>(params).is_none());
                    end = Some(turn_end(params));
                }
                _ => {}
            }
        }
        assert_eq!(client.as_deref(), Some("t1"), "l’accusé « en traitement » est lu");
        assert_eq!(errors.len(), 1);
        assert!(!errors[0].will_retry);
        assert!(errors[0].message.contains("is not supported"));
        let (turn, failure) = end.expect("fin de tour");
        assert!(turn.is_some());
        assert!(failure.unwrap().contains("is not supported"));
        assert_eq!(turn_end(&json!({ "turn": { "id": "t", "status": "completed", "error": null } })).1, None);
        assert_eq!(turn_end(&json!({})), (None, None));
    }

    #[test]
    fn the_plan_update_becomes_the_plan() {
        let params = json!({ "threadId": "t", "turnId": "u", "explanation": null, "plan": [
            { "step": "Lire le guide", "status": "completed" },
            { "step": "Créer la page", "status": "inProgress" },
            { "step": "Vérifier", "status": "pending" },
        ] });
        assert_eq!(
            plan_from_update(&params).unwrap(),
            vec![
                PlanStep { text: "Lire le guide".into(), status: PlanStatus::Completed },
                PlanStep { text: "Créer la page".into(), status: PlanStatus::InProgress },
                PlanStep { text: "Vérifier".into(), status: PlanStatus::Pending },
            ]
        );
        assert_eq!(plan_from_update(&json!({})), None);
    }

    #[test]
    fn modes_become_codex_policies() {
        let roots = vec!["/projet".to_string()];
        let (approval, sandbox, turn) = policy(Autonomy::Workspace, &roots, false, false);
        assert_eq!((approval, sandbox), (json!("on-request"), json!("workspace-write")));
        assert_eq!(
            turn,
            json!({ "type": "workspaceWrite", "writableRoots": ["/projet"], "networkAccess": true,
                    "excludeSlashTmp": true, "excludeTmpdirEnvVar": true })
        );
        // « Accord à chaque action » : une carte par action, partout ; acceptée, l’action écrit dans le dossier.
        for windows in [false, true] {
            let (approval, sandbox, strict) = policy(Autonomy::Strict, &roots, false, windows);
            assert_eq!((approval, sandbox), (json!("untrusted"), json!("workspace-write")), "windows : {windows}");
            assert_eq!(strict, turn, "windows : {windows}");
        }
        assert_eq!(policy(Autonomy::Auto, &roots, false, false).1, json!("danger-full-access"));
        assert_eq!(policy(Autonomy::Ask, &roots, false, false).0, json!("on-request"));
        assert_eq!(policy(Autonomy::Ask, &roots, false, true).1, json!("danger-full-access"));
        assert_eq!(policy(Autonomy::Workspace, &roots, false, true).1, json!("workspace-write"));
        assert_eq!(policy(Autonomy::Auto, &roots, true, false).1, json!("read-only"));
    }

    /// Windows : un bac à sable sans droits d’administrateur, sauf si l’utilisateur a choisi le sien.
    #[test]
    fn windows_gets_a_sandbox_unless_the_user_chose_one() {
        let sandbox = |config: &str| windows_sandbox(Some(&toml::from_str(config).unwrap())).join(" ");
        for config in ["", "model = \"m\"\n[windows]\nallow_mxc = false"] {
            let chosen = sandbox(config);
            assert!(chosen.contains("windows.sandbox=\"unelevated\"") && chosen.contains("features.prefer_mxc=true"), "{chosen}");
        }
        assert_eq!(windows_sandbox(None).join(" "), sandbox(""));
        let unelevated = sandbox("[windows]\nsandbox = \"unelevated\"");
        assert!(unelevated.contains("prefer_mxc") && !unelevated.contains("windows.sandbox"), "{unelevated}");
        for config in ["[windows]\nsandbox = \"elevated\"", "[windows]\nsandbox = \"mxc\"", "[features]\nelevated_windows_sandbox = true"] {
            assert!(sandbox(config).is_empty(), "{config}");
        }
        let rule = "invalid thread settings override: invalid value for `sandbox_mode`: `DangerFullAccess` is not in the allowed set [ReadOnly, WorkspaceWrite] (set by C:\\ProgramData\\OpenAI\\Codex\\requirements.toml)";
        let shown = imposed(rule).unwrap().message;
        assert!(shown.starts_with("Une règle de ce poste") && shown.ends_with("requirements.toml)"), "{shown}");
        assert!(imposed("délai").is_none());
    }

    #[test]
    fn sent_parameters_are_checked_by_the_generated_types() {
        assert!(typed::<g::TurnStartParams>(json!({ "threadId": "t", "input": input("Bonjour", &[]) })).is_ok());
        assert!(typed::<g::TurnStartParams>(json!({ "input": "pas une liste" })).is_err());
        let files = [
            InputFile { path: "/tmp/a.png".into(), name: "a.png".into(), mime_type: None },
            InputFile { path: "/tmp/b.pdf".into(), name: "b.pdf".into(), mime_type: None },
        ];
        let sent = input("Regarde", &files);
        assert_eq!(sent[1], json!({ "type": "localImage", "path": "/tmp/a.png" }));
        assert!(sent[0]["text"].as_str().unwrap().ends_with("Fichiers joints :\n- /tmp/b.pdf"));
    }

    #[test]
    fn thread_items_become_activities() {
        let item: g::ThreadItem = serde_json::from_value(json!({
            "type": "fileChange", "id": "f1", "status": "completed",
            "changes": [
                { "path": "a.txt", "kind": { "type": "update" }, "diff": "--- a\n+++ b\n-x\n+y\n+z\n" },
                { "path": "rapport.pdf", "kind": { "type": "add" }, "diff": "1\n2\n" }
            ]
        }))
        .unwrap();
        let activity = activity_from_item(&item, true).unwrap();
        assert_eq!(activity.kind, ActivityKind::File);
        let actions = activity.actions.unwrap();
        assert_eq!((actions[0].added, actions[0].removed), (Some(2), Some(1)));
        assert_eq!((actions[1].added, actions[1].removed), (Some(2), Some(0)));
        assert_eq!(activity.files, Some(vec!["rapport.pdf".to_string()]));

        let command: g::ThreadItem = serde_json::from_value(json!({
            "type": "commandExecution", "id": "c1", "command": "cat a.txt", "cwd": "/projet", "status": "inProgress",
            "source": "agent", "commandActions": [{ "type": "read", "command": "cat a.txt", "name": "a.txt", "path": "/projet/a.txt" }]
        }))
        .unwrap();
        let activity = activity_from_item(&command, false).unwrap();
        assert_eq!(activity.status, ActivityStatus::Running);
        assert_eq!(activity.actions.unwrap()[0].path.as_deref(), Some("/projet/a.txt"));
    }

    /// Image créée par Codex : le chemin du fichier enregistré passe avant les données en ligne, qui ne survivent pas à
    /// l’enregistrement du relevé.
    #[test]
    fn a_generated_image_is_shown_from_its_saved_file() {
        let activity = |value: Value, completed| {
            activity_from_item(&serde_json::from_value::<g::ThreadItem>(value).unwrap(), completed).expect("activité")
        };
        let running = activity(json!({ "type": "imageGeneration", "id": "i1", "status": "in_progress", "result": "" }), false);
        assert_eq!((running.kind, running.status, running.images), (ActivityKind::Tool, ActivityStatus::Running, None));
        let saved = activity(
            json!({ "type": "imageGeneration", "id": "i1", "status": "completed", "result": "iVBORw0KGgo=",
                "revisedPrompt": "Un chat", "savedPath": "/codex/generated_images/i1.png" }),
            true,
        );
        // Titre que le relevé reconnaît pour montrer l’image sous la réponse (`producedImages`).
        assert_eq!(saved.title, "Génération d’image");
        assert_eq!(saved.detail.as_deref(), Some("Un chat"));
        assert_eq!(saved.images, Some(vec!["/codex/generated_images/i1.png".to_string()]));
        let stored = activity(
            json!({ "type": "imageGeneration", "id": "i2", "status": "completed", "fileId": "f", "savedPath": "/codex/i2.png" }),
            true,
        );
        assert_eq!(stored.images, Some(vec!["/codex/i2.png".to_string()]));
        let inline = activity(json!({ "type": "imageGeneration", "id": "i3", "status": "completed", "result": "iVBORw0KGgo=" }), true);
        assert_eq!(inline.images, Some(vec!["data:image/png;base64,iVBORw0KGgo=".to_string()]));
        let failed = activity(
            json!({ "type": "imageGeneration", "id": "i4", "status": "completed", "result": "",
                "failure": { "type": "usageLimitExceeded", "limitId": "images" } }),
            true,
        );
        assert_eq!((failed.status, failed.images), (ActivityStatus::Failed, None));
        assert!(failed.content.unwrap().contains("usageLimitExceeded"));
    }

    /// Orienter une réponse accepte les mêmes fichiers qu’un envoi : `turn/steer` prend images et texte.
    #[test]
    fn a_steered_message_carries_its_files() {
        let files = [
            InputFile { path: "/tmp/a.png".into(), name: "a.png".into(), mime_type: None },
            InputFile { path: "/tmp/b.pdf".into(), name: "b.pdf".into(), mime_type: None },
        ];
        let sent = typed::<g::TurnSteerParams>(
            json!({ "threadId": "t", "expectedTurnId": "u", "clientUserMessageId": "m", "input": input("Regarde", &files) }),
        )
        .unwrap();
        assert_eq!(sent["input"][1], json!({ "type": "localImage", "path": "/tmp/a.png" }));
        assert_eq!(sent["input"][0]["text"].as_str().unwrap().matches("/tmp/b.pdf").count(), 1);
    }

    #[test]
    fn commands_and_spawned_agents_become_tasks() {
        let mut tasks = HashMap::new();
        let item = |value: Value| serde_json::from_value::<g::ThreadItem>(value).unwrap();
        let running = item(json!({ "type": "commandExecution", "id": "c1", "command": "npm run dev\n", "cwd": "/projet",
            "status": "inProgress", "source": "agent", "commandActions": [] }));
        let task = track_tasks(&mut tasks, &running, false).pop().unwrap();
        assert_eq!((task.kind, task.title.as_str(), task.background, task.stoppable), (TaskKind::Command, "npm run dev", false, false));
        let failed = item(json!({ "type": "commandExecution", "id": "c1", "command": "npm run dev", "cwd": "/projet",
            "status": "failed", "exitCode": 1, "source": "agent", "commandActions": [] }));
        assert_eq!(track_tasks(&mut tasks, &failed, true)[0].status, TaskStatus::Failed);
        assert!(tasks.is_empty());

        let spawn = item(json!({ "type": "collabAgentToolCall", "id": "s1", "tool": "spawnAgent", "status": "completed",
            "prompt": "Relis le module\npuis réponds", "senderThreadId": "t0", "receiverThreadIds": ["t1"],
            "agentsStates": { "t1": { "status": "pendingInit" } } }));
        let agent = track_tasks(&mut tasks, &spawn, true).pop().unwrap();
        assert_eq!((agent.kind, agent.title.as_str(), agent.background, agent.status), (TaskKind::Agent, "Relis le module", true, TaskStatus::Running));
        let wait = item(json!({ "type": "collabAgentToolCall", "id": "w1", "tool": "wait", "status": "completed",
            "senderThreadId": "t0", "receiverThreadIds": ["t1"], "agentsStates": { "t1": { "status": "completed", "message": "ok" } } }));
        assert_eq!(track_tasks(&mut tasks, &wait, true)[0].status, TaskStatus::Completed);
        assert!(track_tasks(&mut tasks, &wait, true).is_empty());
    }

    #[test]
    fn a_sub_agent_keeps_its_course_out_of_the_conversation() {
        let mut state = State { thread_id: Some("main".into()), ..State::default() };
        let started = serde_json::from_value::<g::ThreadItem>(json!({ "type": "subAgentActivity", "id": "call_1", "kind": "started",
            "model": "gpt-6-luna", "reasoningEffort": "high", "agentThreadId": "t1", "agentPath": "/root/read_file", "startedAtMs": 7 }))
        .unwrap();
        let task = track_tasks(&mut state.tasks, &started, true).pop().unwrap();
        assert_eq!((task.title.as_str(), task.background, task.stoppable, task.started_at), ("read file", true, true, 7));
        assert!(track_child(&mut state, "inconnu", "turn/started", &json!({ "turn": { "id": "u0" } })).is_empty());
        track_child(&mut state, "t1", "turn/started", &json!({ "turn": { "id": "u1" } }));
        assert_eq!(state.child_turns["t1"], "u1");
        let command = json!({ "item": { "type": "commandExecution", "id": "e1", "command": "cat a.txt", "cwd": "/projet",
            "status": "completed", "aggregatedOutput": "bonjour", "commandActions": [], "source": "agent" } });
        let events = track_child(&mut state, "t1", "item/completed", &command);
        assert!(matches!(&events[..], [HarnessEvent::TaskActivity { task_id, activity }]
            if task_id == "t1" && activity.content.as_deref() == Some("bonjour")));
        let said = json!({ "item": { "type": "agentMessage", "id": "m1", "text": "bonjour" } });
        // Son texte va dans sa tâche, après ses outils ; c’est aussi son compte rendu.
        assert!(matches!(&track_child(&mut state, "t1", "item/completed", &said)[..], [HarnessEvent::TaskText { task_id, item_id, content, replace: Some(true) }, HarnessEvent::Task(task)]
            if task_id == "t1" && item_id == "m1" && content == "bonjour" && task.result.as_deref() == Some("bonjour")));
        let ended = track_child(&mut state, "t1", "turn/completed", &json!({ "turn": { "id": "u1", "status": "completed" } }));
        assert!(matches!(&ended[..], [HarnessEvent::Task(task)] if task.status == TaskStatus::Completed));
        assert!(state.child_turns.is_empty());
    }

    /// Fini pendant une réponse, le résultat reste à rendre ; un `wait` qui le cite l’a donné (AP-138).
    #[test]
    fn a_result_stays_until_a_wait_reads_it() {
        let mut state = State { thread_id: Some("main".into()), turn_id: Some("autre".into()), ..State::default() };
        let mut task = AgentTask::new("t1", TaskKind::Agent, "Relire");
        task.finish(TaskStatus::Completed, None);
        state.tasks.insert("t1".into(), task);
        let item = |value: Value| serde_json::from_value::<g::ThreadItem>(value).unwrap();
        assert!(keep_result(&mut state, "t1"));
        assert_eq!(state.unreported.len(), 1);
        let wait = item(json!({ "type": "collabAgentToolCall", "id": "w1", "tool": "wait", "status": "completed",
            "senderThreadId": "main", "receiverThreadIds": ["t1"], "agentsStates": { "t1": { "status": "completed" } } }));
        note_read(&mut state, &wait, true);
        assert!(state.unreported.is_empty());
        // La fin du sous-agent, arrivée après le `wait`, ne le remet pas ; relancé, il rendra de nouveau.
        assert!(!keep_result(&mut state, "t1"));
        track_child(&mut state, "t1", "turn/started", &json!({ "turn": { "id": "u2" } }));
        track_child(&mut state, "t1", "turn/completed", &json!({ "turn": { "id": "u2", "status": "completed" } }));
        assert!(keep_result(&mut state, "t1"));
    }

    /// Jetons d’un appel du modèle (AP-17) : `tokenUsage.last` ; un champ manquant, rien.
    #[test]
    fn last_usage_reads_the_last_call() {
        let params = json!({ "threadId": "t", "turnId": "u", "tokenUsage": {
            "total": { "inputTokens": 900, "outputTokens": 90 }, "last": { "inputTokens": 300, "outputTokens": 30 } } });
        assert_eq!(last_usage(&params), Some((300, 30)));
        assert_eq!(last_usage(&json!({ "tokenUsage": { "last": { "inputTokens": 1 } } })), None);
    }
}
