//! Claude Code : `claude -p` en `stream-json` dans les deux sens. Le processus reste ouvert d’un message à l’autre ;
//! les demandes d’autorisation arrivent comme requêtes de contrôle (`can_use_tool`) et repartent comme réponses.
//! Aucun schéma n’est publié : les messages sont lus d’après les types du SDK, et un message inconnu est ignoré.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::event::{
    with_reason, ActionType, Activity, ActivityAction, ActivityKind, ActivityStatus, ApprovalOption, ApprovalRequest,
    plan_from_todos, AgentTask, DeliveryState, HarnessEvent, OptionKind, SessionStatus, TaskKind, TaskStatus,
};
use super::adapters::process::LineProcess;
use super::unavailable;
use super::session::{attached_list, message_text, write_prompt, write_settings, Autonomy, InputFile, Launch, Model, Sink, StartOptions};
use super::{checked_dir, command, simple_value};
use crate::kernel::error::{AppError, AppResult};
mod translation;
use translation::{PLAN_TOOL, approval_for, child_events, result_text, result_usage, text};
pub(super) use translation::{ToolUse, tool_use, track_task};
#[cfg(test)]
pub(super) use translation::tool_activity;
mod arguments;
pub(super) use arguments::{ClaudeOptions, claude_arguments, claude_options};
#[cfg(test)]
pub(super) use arguments::permission_mode;
#[cfg(test)]
pub(in crate::agents) use arguments::absolute_rule;
use arguments::RULE_HOOK;
mod catalog;
use catalog::exact_model;
#[cfg(test)]
use catalog::catalog;
pub use catalog::{models, servers};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Block {
    Text,
    Thinking,
    Other,
}

struct Pending {
    request_id: String,
    input: Value,
    suggestions: Option<Value>,
}

#[derive(Default)]
struct State {
    session_id: Option<String>,
    /// Dernier modèle que le CLI a déclaré avoir lancé.
    model: Option<String>,
    closed: bool,
    responding: bool,
    sequence: u64,
    /// Message en cours de diffusion et type de chacun de ses blocs.
    stream_message: Option<String>,
    streamed: HashSet<String>,
    blocks: HashMap<i64, Block>,
    activities: HashMap<String, Activity>,
    /// Réflexions ouvertes, terminées à leur `content_block_stop`.
    thinking: HashSet<String>,
    approvals: HashMap<String, Pending>,
    /// Motif d’un message d’erreur synthétique du CLI (non connecté, quota).
    cli_error: Option<String>,
    /// Tâches de l’agent en cours (`task_started`), par identifiant de tâche du CLI.
    tasks: HashMap<String, AgentTask>,
    /// Appel d’outil qui a lancé un sous-agent → tâche qui montre son déroulé (la sienne, ou celle du sous-agent qui
    /// l’a lancé).
    owners: HashMap<String, String>,
    /// Outils en cours des sous-agents, avec leur tâche.
    child_activities: HashMap<String, (String, Activity)>,
    /// Fichiers de sortie des commandes de fond.
    outputs: HashMap<String, std::path::PathBuf>,
    /// Requêtes de contrôle d’Alfred (`stop_task`) qui attendent leur réponse.
    controls: HashMap<String, tokio::sync::oneshot::Sender<Result<(), String>>>,
}

impl State {
    /// Retient quelle tâche montre le déroulé du sous-agent lancé par un appel d’outil (`task_started`).
    fn own(&mut self, message: &Value) {
        let (true, Some(id), Some(tool)) =
            (message["subtype"] == "task_started", message["task_id"].as_str(), message["tool_use_id"].as_str())
        else {
            return;
        };
        if message["task_type"] != "local_agent" {
            return;
        }
        // Lancé par un sous-agent : il se montre dans la tâche de celui-ci.
        let through = self.child_activities.get(tool).map(|(task, _)| task.clone());
        self.owners.insert(tool.to_owned(), through.unwrap_or_else(|| id.to_owned()));
    }

    /// Commande de fond lancée par l’outil `tool` : sa commande et son fichier de sortie, annoncé dans le résultat
    /// (« Output is being written to: … »). Rend la tâche complétée.
    fn background_output(&mut self, tool: &str, command: Option<&str>, result: &str) -> Option<AgentTask> {
        let task = self
            .tasks
            .values_mut()
            .find(|task| task.kind == TaskKind::Command && task.item_id.as_deref() == Some(tool))?;
        let path = result.split_once("is being written to: ")?.1;
        let path = &path[..path.find(".output")? + ".output".len()];
        let file = super::task_output::output_file(&task.task_id, path)?;
        task.output = true;
        task.detail = task.detail.take().or_else(|| command.map(str::to_owned));
        let task = task.clone();
        self.outputs.insert(task.task_id.clone(), file);
        Some(task)
    }
}

/// Décision de Rust sur une demande d’autorisation, avant toute carte.
#[derive(Debug, PartialEq)]
enum Decision {
    Allow,
    Deny(String),
    Ask,
}

fn decide(tool: &str, autonomy: Autonomy, one_shot: bool) -> Decision {
    if tool == PLAN_TOOL && !one_shot {
        // Le plan ne touche à rien : il ne demande jamais d’accord.
        return Decision::Allow;
    }
    if tool == "AskUserQuestion" {
        return Decision::Deny("Pose ta question directement dans ta réponse : l’utilisateur te répondra dans la conversation.".into());
    }
    if one_shot {
        return Decision::Deny("Aucun outil n’est disponible pour cet appel.".into());
    }
    match autonomy {
        Autonomy::Auto => Decision::Allow,
        Autonomy::Workspace => Decision::Deny("Refusé : en mode espace de travail, tu n’agis que dans ton dossier de travail.".into()),
        Autonomy::Ask | Autonomy::Strict => Decision::Ask,
    }
}

/// Message de l’utilisateur écrit sur l’entrée du CLI. Son `uuid` est l’identifiant du tour d’Alfred : Claude Code le
/// renvoie dans son écho (`--replay-user-messages`), qui accuse réception de ce tour-là. Un identifiant qui n’est pas
/// un UUID n’est pas transmis.
fn user_message(text: &str, client_id: Option<&str>) -> Value {
    let mut message = json!({
        "type": "user",
        "message": { "role": "user", "content": [{ "type": "text", "text": text }] },
        "parent_tool_use_id": null,
    });
    if let Some(client) = client_id.filter(|client| uuid::Uuid::parse_str(client).is_ok()) {
        message["uuid"] = Value::from(client);
    }
    message
}

pub struct Claude {
    process: Arc<LineProcess>,
    inner: Arc<Inner>,
}

struct Inner {
    sink: Sink,
    autonomy: Autonomy,
    one_shot: bool,
    granted: crate::agents::harness_commands::Granted,
    conversation: Option<String>,
    limits: super::unattended::Limits,
    own: super::own_folders::OwnFolders,
    cwd: String,
    state: Mutex<State>,
    process: Mutex<Option<std::sync::Weak<LineProcess>>>,
}

impl Inner {
    fn emit(&self, event: HarnessEvent) {
        self.sink.emit(event);
    }

    fn write(&self, message: &Value) -> AppResult<()> {
        let process = self.process.lock().ok().and_then(|process| process.clone()).and_then(|weak| weak.upgrade());
        Ok(process.ok_or_else(unavailable)?.write(message)?)
    }

    /// Modèle déclaré par le CLI (message `init`, réponse) : annoncé quand il change.
    fn launched(&self, model: &Value) {
        let Some(model) = model.as_str().and_then(exact_model) else { return };
        let changed = self.state.lock().is_ok_and(|mut state| {
            let changed = state.model.as_deref() != Some(model);
            state.model = Some(model.to_owned());
            changed
        });
        if changed {
            self.emit(HarnessEvent::Model { model: model.to_owned() });
        }
    }

    fn respond(&self, request_id: &str, response: Value) -> AppResult<()> {
        self.write(&json!({ "type": "control_response", "response": { "subtype": "success", "request_id": request_id, "response": response } }))
    }

    fn handle_line(&self, line: &str) {
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            return;
        };
        match message["type"].as_str() {
            Some("system") if message["task_id"].is_string() => {
                let (task, output) = match self.state.lock() {
                    Ok(mut state) => {
                        state.own(&message);
                        let task = track_task(&mut state.tasks, &message);
                        let ended = task.as_ref().filter(|task| task.status.finished());
                        let output = ended.and_then(|task| state.outputs.get(&task.task_id).cloned());
                        (task, output)
                    }
                    Err(_) => return,
                };
                if let Some(mut task) = task {
                    // La sortie d’une commande finie reste lisible après la session. Lecture bornée, sur le fil du CLI.
                    if let Some(path) = output {
                        task.result = super::task_output::tail(&path).ok().filter(|text| !text.trim().is_empty());
                    }
                    self.emit(HarnessEvent::Task(task));
                }
            }
            Some("control_response") => {
                let response = &message["response"];
                let Some(id) = response["request_id"].as_str() else { return };
                let waiting = self.state.lock().ok().and_then(|mut state| state.controls.remove(id));
                if let Some(waiting) = waiting {
                    let outcome = if response["subtype"] == "success" {
                        Ok(())
                    } else {
                        Err(response["error"].as_str().unwrap_or("refus du CLI").to_owned())
                    };
                    let _ = waiting.send(outcome);
                }
            }
            Some("system") => {
                let id = message["session_id"].as_str();
                if message["subtype"] == "init" {
                    if let Some(id) = id {
                        let fresh = self.state.lock().is_ok_and(|mut state| {
                            let fresh = state.session_id.as_deref() != Some(id);
                            state.session_id = Some(id.to_owned());
                            fresh
                        });
                        if fresh {
                            self.emit(HarnessEvent::Session { session_id: id.to_owned() });
                        }
                    }
                    self.launched(&message["model"]);
                }
            }
            // Message d’un sous-agent : il va dans sa tâche, jamais dans le fil.
            Some("stream_event" | "assistant" | "user") if message["parent_tool_use_id"].is_string() => {
                self.handle_child(&message)
            }
            Some("stream_event") => self.handle_stream(&message["event"]),
            Some("assistant") => {
                // Un autre modèle peut répondre à la place de celui du départ (modèle de repli du CLI).
                if message["error"].is_null() {
                    self.launched(&message["message"]["model"]);
                }
                self.handle_assistant(&message["message"], &message["error"])
            }
            // Écho d’un message de l’utilisateur (`--replay-user-messages`) : Claude Code l’a reçu.
            Some("user") if message["isReplay"] == true => {
                if let Some(client) = message["uuid"].as_str() {
                    self.emit(HarnessEvent::delivery(client, DeliveryState::Received));
                }
            }
            Some("user") => self.handle_tool_results(&message["message"]["content"]),
            Some("control_request") => {
                self.handle_control(message["request_id"].as_str().unwrap_or_default(), &message["request"])
            }
            Some("result") => self.handle_result(&message),
            _ => {}
        }
    }

    fn handle_child(&self, message: &Value) {
        let out = self.state.lock().map(|mut state| child_events(&mut state, message)).unwrap_or_default();
        for event in out {
            self.emit(event);
        }
    }

    fn handle_stream(&self, event: &Value) {
        let mut out = Vec::new();
        {
            let Ok(mut state) = self.state.lock() else { return };
            if event["type"] == "message_start" {
                state.stream_message = event["message"]["id"].as_str().map(str::to_owned);
                state.blocks.clear();
                return;
            }
            let Some(message_id) = state.stream_message.clone() else { return };
            let index = event["index"].as_i64().unwrap_or(0);
            let item = format!("{message_id}-{index}");
            match event["type"].as_str() {
                Some("content_block_start") => {
                    let block = match event["content_block"]["type"].as_str() {
                        Some("text") => Block::Text,
                        Some("thinking") => Block::Thinking,
                        _ => Block::Other,
                    };
                    state.blocks.insert(index, block);
                    if block == Block::Thinking {
                        state.thinking.insert(item.clone());
                        out.push(HarnessEvent::Activity(Activity::new(
                            item,
                            ActivityKind::Analysis,
                            "Analyse",
                            ActivityStatus::Running,
                        )));
                    }
                }
                Some("content_block_delta") => {
                    let delta = &event["delta"];
                    match (delta["type"].as_str(), delta["text"].as_str(), delta["thinking"].as_str()) {
                        (Some("text_delta"), Some(text), _) if !text.is_empty() => {
                            state.streamed.insert(message_id);
                            out.push(HarnessEvent::text(item, text, false));
                        }
                        (Some("thinking_delta"), _, Some(thinking)) if !thinking.is_empty() => {
                            out.push(HarnessEvent::delta(item, thinking));
                        }
                        _ => {}
                    }
                }
                Some("content_block_stop") if state.blocks.get(&index) == Some(&Block::Thinking) => {
                    state.thinking.remove(&item);
                    out.push(HarnessEvent::Activity(Activity::new(
                        item,
                        ActivityKind::Analysis,
                        "Analyse",
                        ActivityStatus::Completed,
                    )));
                }
                _ => {}
            }
        }
        for event in out {
            self.emit(event);
        }
    }

    fn handle_assistant(&self, message: &Value, error: &Value) {
        let mut out = Vec::new();
        {
            let Ok(mut state) = self.state.lock() else { return };
            state.sequence += 1;
            let message_id = message["id"].as_str().map(str::to_owned).unwrap_or_else(|| format!("message-{}", state.sequence));
            let blocks = message["content"].as_array().cloned().unwrap_or_default();
            // Sans compte connecté ou sur un refus de l’API, le CLI fabrique un message assistant qui porte l’erreur :
            // ce n’est pas une réponse de l’agent, le résultat en erreur qui suit l’affiche.
            if !error.is_null() || message["model"] == "<synthetic>" {
                let reason: Vec<&str> =
                    blocks.iter().filter(|block| block["type"] == "text").filter_map(|block| block["text"].as_str()).collect();
                if !reason.is_empty() {
                    state.cli_error = Some(reason.join("\n"));
                }
                return;
            }
            for (index, block) in blocks.iter().enumerate() {
                match (block["type"].as_str(), block["id"].as_str()) {
                    (Some("tool_use"), Some(id)) => {
                        match tool_use(id, block["name"].as_str().unwrap_or("outil"), &block["input"]) {
                            ToolUse::Activity(activity) => {
                                state.activities.insert(id.to_owned(), activity.clone());
                                out.push(HarnessEvent::Activity(activity));
                            }
                            ToolUse::Plan(plan) => out.push(plan),
                            ToolUse::Hidden => {}
                        }
                    }
                    (Some("text"), _) if !state.streamed.contains(&message_id) => {
                        if let Some(text) = block["text"].as_str().filter(|text| !text.is_empty()) {
                            // Message arrivé sans diffusion (erreur du CLI, reprise) : son texte complet.
                            out.push(HarnessEvent::text(format!("{message_id}-text-{index}"), text, true));
                        }
                    }
                    _ => {}
                }
            }
        }
        for event in out {
            self.emit(event);
        }
    }

    fn handle_tool_results(&self, content: &Value) {
        let mut out = Vec::new();
        if let Ok(mut state) = self.state.lock() {
            for block in content.as_array().into_iter().flatten() {
                let Some(id) = block["tool_use_id"].as_str() else { continue };
                if block["type"] != "tool_result" {
                    continue;
                }
                let Some(mut activity) = state.activities.remove(id) else { continue };
                if let Some(output) = result_text(&block["content"]) {
                    if let Some(task) = state.background_output(id, activity.detail.as_deref(), &output) {
                        out.push(HarnessEvent::Task(task));
                    }
                    activity.content = Some(output);
                }
                activity.status =
                    if block["is_error"] == true { ActivityStatus::Failed } else { ActivityStatus::Completed };
                out.push(HarnessEvent::Activity(activity));
            }
        }
        for event in out {
            self.emit(event);
        }
    }

    /// Dans un passage d’automatisation, personne ne répond à une carte : le cœur répond (AP-68).
    fn unattended(&self, tool: &str, input: &Value) -> Decision {
        use super::unattended::Request;
        let decision = decide(tool, self.autonomy, self.one_shot);
        if self.one_shot || matches!(tool, PLAN_TOOL | "AskUserQuestion") {
            return decision;
        }
        let paths: Vec<String> = ["file_path", "notebook_path", "path"].iter().filter_map(|key| text(&input[*key]).map(str::to_owned)).collect();
        let request = match tool {
            "Bash" | "PowerShell" => Request::Command { command: input["command"].as_str().unwrap_or_default(), cwd: Path::new(&self.cwd) },
            "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => Request::Write(&paths),
            "Read" | "Glob" | "Grep" => Request::Read(&paths),
            tool => Request::Other(tool),
        };
        match super::unattended::answer(self.sink.state(), self.conversation.as_deref(), self.autonomy, &self.limits, request) {
            Some(Ok(())) => Decision::Allow,
            Some(Err(reason)) => Decision::Deny(reason),
            None => decision,
        }
    }

    /// L’outil reste-t-il dans les dossiers déjà donnés ? Claude Code demande alors pour une commande qu’il ne connaît pas,
    /// un lien, ou un dossier ajouté à la fiche depuis l’ouverture. Une règle de l’utilisateur et les fichiers que Claude
    /// Code protège (`.git`, `.claude`) gardent leur carte.
    fn already_granted(&self, tool: &str, input: &Value, reason: Option<&str>, shell: Option<crate::agents::harness_commands::Shell>) -> bool {
        if self.one_shot || matches!(reason, Some("rule" | "safetyCheck" | "hook")) {
            return false;
        }
        let state = self.sink.state();
        let paths: Vec<String> = ["file_path", "notebook_path", "path"].iter().filter_map(|key| text(&input[*key]).map(str::to_owned)).collect();
        match (tool, self.autonomy) {
            ("Read" | "Glob" | "Grep", Autonomy::Ask | Autonomy::Workspace) => self.own.hold(state, &paths, false),
            ("Edit" | "MultiEdit" | "Write" | "NotebookEdit", Autonomy::Ask | Autonomy::Workspace) => self.own.hold(state, &paths, true),
            // « Seulement dans son dossier » : le bac à sable lance déjà ces commandes sans demande.
            (_, Autonomy::Ask) if shell.is_some() => {
                let windows = matches!(shell, Some(crate::agents::harness_commands::Shell::PowerShell)) || cfg!(windows);
                self.own.keep(state, input["command"].as_str().unwrap_or_default(), windows)
            }
            _ => false,
        }
    }

    fn handle_control(&self, request_id: &str, request: &Value) {
        if request["subtype"] == "hook_callback" && request["callback_id"] == RULE_HOOK {
            let rule = crate::agents::agent_outside::RULE;
            let _ = self.respond(request_id, json!({ "hookSpecificOutput": { "hookEventName": "SubagentStart", "additionalContext": rule } }));
            return;
        }
        if request["subtype"] != "can_use_tool" {
            let _ = self.write(&json!({ "type": "control_response", "response": { "subtype": "error", "request_id": request_id, "error": "Requête non prise en charge par Alfred." } }));
            return;
        }
        let tool = request["tool_name"].as_str().unwrap_or("outil");
        let input = request["input"].clone();
        // La CLI `alfred` seule, sans rien d’enchaîné : le cœur vérifie chaque commande, rien à demander. Le script d’un
        // skill permis passe aussi, de toutes les façons de l’écrire, que les règles du lancement ne citent pas (AP-59).
        let shell = match tool {
            "Bash" => Some(crate::agents::harness_commands::Shell::Posix),
            // Windows sans Git Bash : Claude Code passe par PowerShell.
            "PowerShell" => Some(crate::agents::harness_commands::Shell::PowerShell),
            _ => None,
        };
        let known = !self.one_shot
            && shell.zip(input["command"].as_str()).is_some_and(|(shell, command)| {
                crate::agents::harness_commands::is_alfred_command(command, shell)
                    || crate::agents::harness_commands::is_granted_command(command, shell, &self.granted, Path::new(&self.cwd))
            });
        let known = known || self.already_granted(tool, &input, request["decision_reason_type"].as_str(), shell);
        let decision = if known { Decision::Allow } else { self.unattended(tool, &input) };
        let what = || format!("{tool} {input} ({})", request["decision_reason"].as_str().unwrap_or("sans raison"));
        match decision {
            Decision::Allow => {
                let _ = self.respond(request_id, json!({ "behavior": "allow", "updatedInput": input }));
            }
            Decision::Deny(message) => {
                self.own.log(self.sink.state(), "Claude Code", "refus", &what());
                let _ = self.respond(request_id, json!({ "behavior": "deny", "message": message }));
            }
            Decision::Ask => {
                self.own.log(self.sink.state(), "Claude Code", "carte d’accord", &what());
                let id = format!("claude-{request_id}");
                let suggestions = request["permission_suggestions"]
                    .as_array()
                    .filter(|suggestions| !suggestions.is_empty())
                    .map(|suggestions| Value::Array(suggestions.clone()));
                let card = approval_for(&id, tool, &input, suggestions.is_some());
                if let Ok(mut state) = self.state.lock() {
                    state.approvals.insert(id, Pending { request_id: request_id.to_owned(), input, suggestions });
                }
                self.emit(HarnessEvent::Approval { request: card });
            }
        }
    }

    /// Fin de tour (résultat, interruption, arrêt) : une réflexion ou un outil resté sans suite ne reste pas en cours.
    /// Un outil sans résultat a été interrompu : il est « Arrêté », et non en échec.
    fn settle(state: &mut State) -> Vec<HarnessEvent> {
        let mut out: Vec<HarnessEvent> =
            state.approvals.drain().map(|(id, _)| HarnessEvent::ApprovalClosed { id }).collect();
        out.extend(state.thinking.drain().map(|item| {
            HarnessEvent::Activity(Activity::new(item, ActivityKind::Analysis, "Analyse", ActivityStatus::Completed))
        }));
        out.extend(state.activities.drain().map(|(_, mut activity)| {
            activity.status = ActivityStatus::Cancelled;
            HarnessEvent::Activity(activity)
        }));
        out
    }

    fn handle_result(&self, message: &Value) {
        let mut out;
        {
            let Ok(mut state) = self.state.lock() else { return };
            state.responding = false;
            let cli_error = state.cli_error.take();
            out = Self::settle(&mut state);
            if !message["structured_output"].is_null() {
                out.push(HarnessEvent::Structured { value: message["structured_output"].clone() });
            }
            let subtype = message["subtype"].as_str().unwrap_or("success");
            if message["is_error"] == true || subtype != "success" {
                let errors = message["errors"]
                    .as_array()
                    .map(|errors| errors.iter().map(|error| error.as_str().map(str::to_owned).unwrap_or_else(|| error.to_string())).collect::<Vec<_>>().join(" · "))
                    .filter(|text| !text.is_empty());
                let reason = message["result"].as_str().filter(|text| !text.is_empty()).map(str::to_owned).or(errors).or(cli_error);
                // Une interruption demandée n’est pas une erreur à afficher.
                if subtype != "error_during_execution" || reason.is_some() {
                    out.push(HarnessEvent::error(with_reason("Claude Code n’a pas pu terminer sa réponse", reason.as_deref())));
                }
            }
            if let Some(usage) = result_usage(message) {
                out.push(usage);
            }
            out.push(HarnessEvent::status(SessionStatus::Idle));
        }
        for event in out {
            self.emit(event);
        }
    }

    fn handle_exit(&self, reason: Option<String>) {
        let out = {
            let Ok(mut state) = self.state.lock() else { return };
            if state.closed {
                return;
            }
            state.closed = true;
            // Avant d’annoncer leur fin : mortes avec le CLI, elles relanceront l’agent.
            self.sink.exited();
            let mut out = Self::settle(&mut state);
            // Les tâches de fond meurent avec le CLI.
            out.extend(state.tasks.drain().filter(|(_, task)| !task.status.finished()).map(|(_, mut task)| {
                task.finish(TaskStatus::Stopped, None);
                HarnessEvent::Task(task)
            }));
            state.controls.clear();
            out
        };
        for event in out {
            self.emit(event);
        }
        self.emit(HarnessEvent::error(format!(
            "Claude Code s’est arrêté{}. Envoyer un message relance la conversation.",
            reason.map(|reason| format!(" : {reason}")).unwrap_or_default()
        )));
        self.emit(HarnessEvent::status(SessionStatus::Closed));
    }
}

impl Claude {
    pub fn start(launch: Launch) -> AppResult<Arc<Self>> {
        let options = &launch.options;
        launch.sink.emit(HarnessEvent::status(SessionStatus::Connecting));
        let prompt = match &options.instructions {
            Some(text) => Some(write_prompt(&launch.state, &launch.handle, text)?),
            None => None,
        };
        let mut roots = Vec::new();
        // Le dossier d’échange de la conversation (le sien seul) : Claude Code relit ses captures
        // (`alfred page_screenshot`) sans carte d’accord, en mode espace de travail aussi.
        if let (Some(conversation), false) = (&options.conversation, options.one_shot) {
            if let Ok(dir) = crate::agents::conversations::exchange_dir(&launch.state, conversation) {
                roots.push(dir.to_string_lossy().to_string());
            }
        }
        // Réglages, plugins et skills du poste lus sur le disque : le fil d’exécution est cédé aux autres tâches.
        let claude = crate::kernel::blocking::run(|| claude_options(launch.state.port::<dyn crate::skills::api::SkillCommands>().as_ref(), options, roots));
        let mut arguments = claude_arguments(&claude, launch.token.as_ref().map(|_| launch.port), prompt.as_deref())?;
        // Un poste a des centaines de skills : la ligne de commande de Windows (32 Kio) ne les tiendrait pas.
        if let Some(at) = arguments.iter().position(|argument| argument == "--settings").filter(|_| options.fenced_agent.is_some()) {
            let file = write_settings(&launch.state, &launch.handle, &arguments[at + 1])?;
            arguments[at + 1] = file.to_string_lossy().into_owned();
        }
        let mut command = command(&launch.program, Some(&options.cwd));
        command.args(arguments);
        if let Some(token) = &launch.token {
            command.envs(launch.state.port::<dyn crate::kernel::contracts::app::AlfredCli>().harness_env(&launch.state, launch.port, token));
        }
        if !options.one_shot {
            // Claude Code 2.1 ne donne sa liste de tâches (`TodoWrite`) qu’aux anciens modèles : Alfred la demande pour
            // tous, sous sa forme d’une seule liste, plutôt que les outils `TaskCreate`/`TaskUpdate`.
            command.env("CLAUDE_CODE_ENABLE_TODO_TOOLS", "1").env("CLAUDE_CODE_ENABLE_TASKS", "0");
            // Le texte des sous-agents (AP-142), comme `--forward-subagent-text` : une version qui ne connaît pas la
            // variable l’ignore, alors qu’une option inconnue ferait échouer le lancement.
            command.env("CLAUDE_CODE_FORWARD_SUBAGENT_TEXT", "1");
        }
        let inner = Arc::new(Inner {
            sink: launch.sink.clone(),
            granted: options.granted(),
            conversation: options.conversation.clone(),
            limits: super::unattended::Limits::of(options),
            own: super::own_folders::OwnFolders::of(options),
            cwd: options.cwd.clone(),
            autonomy: options.autonomy,
            one_shot: options.one_shot,
            state: Mutex::new(State::default()),
            process: Mutex::new(None),
        });
        let (reader, exiting) = (inner.clone(), inner.clone());
        let forget = launch.on_exit();
        let process = LineProcess::spawn(
            &mut command,
            move |line| reader.handle_line(line),
            move |_| {
                let process = exiting.process.lock().ok().and_then(|slot| slot.clone()).and_then(|weak| weak.upgrade());
                let reason = process.and_then(|process| process.stderr_reason());
                exiting.handle_exit(reason);
                forget();
            },
        )
        .map_err(|error| super::not_launched("claude", error))?;
        if let Ok(mut slot) = inner.process.lock() {
            *slot = Some(Arc::downgrade(&process));
        }
        if options.watched {
            let hooks = json!({
                // Un sous-agent ne reçoit pas les consignes de la conversation : la règle lui est donnée à son départ (`agent_outside::RULE`).
                "SubagentStart": [{ "hookCallbackIds": [RULE_HOOK] }],
            });
            process.write(&json!({ "type": "control_request", "request_id": RULE_HOOK, "request": { "subtype": "initialize", "hooks": hooks } }))?;
        }
        // Le CLI n’annonce sa session qu’au premier message : il est prêt dès qu’il est lancé.
        launch.sink.emit(HarnessEvent::status(SessionStatus::Ready));
        Ok(Arc::new(Self { process, inner }))
    }

    pub fn send(&self, text: &str, files: &[InputFile], client_id: Option<&str>) -> AppResult<()> {
        let body = message_text(text, files);
        if body.is_empty() {
            return Ok(());
        }
        {
            let mut state = self.inner.state.lock().map_err(|_| unavailable())?;
            if state.closed {
                return Err(AppError::new("La conversation Claude Code est fermée."));
            }
            if state.responding {
                return Err(AppError::new("Claude Code prépare déjà une réponse."));
            }
            state.responding = true;
        }
        self.inner.emit(HarnessEvent::status(SessionStatus::Responding));
        // Les fichiers joints sont cités par leur chemin : Claude Code les lit lui-même, images comprises.
        let attached = attached_list(&files.iter().collect::<Vec<_>>());
        let written = self.process.write(&user_message(&format!("{body}{attached}"), client_id));
        if written.is_err() {
            // L’échec remonte à l’appelant, qui termine le tour en erreur.
            if let Ok(mut state) = self.inner.state.lock() {
                state.responding = false;
            }
        }
        Ok(written?)
    }

    /// Message envoyé pendant que Claude Code travaille : il est écrit tout de suite dans le flux, sans arrêter le
    /// tour. Claude Code le prend entre deux étapes (après l’outil en cours), répond et poursuit sa tâche, et le tour
    /// se termine par un seul résultat (essai réel du 2026-11-24, `claude` 2.1 en `stream-json`). Hors réponse, c’est
    /// un envoi ordinaire.
    pub fn steer(&self, text: &str, files: &[InputFile], client_id: Option<&str>) -> AppResult<()> {
        let body = message_text(text, files);
        if body.is_empty() {
            return Ok(());
        }
        {
            let state = self.inner.state.lock().map_err(|_| unavailable())?;
            if state.closed {
                return Err(AppError::new("La conversation Claude Code est fermée."));
            }
            if !state.responding {
                drop(state);
                return self.send(text, files, client_id);
            }
        }
        let attached = attached_list(&files.iter().collect::<Vec<_>>());
        Ok(self.process.write(&user_message(&format!("{body}{attached}"), client_id))?)
    }

    pub fn answer(&self, approval: &str, option: &str) -> AppResult<()> {
        let pending = self
            .inner
            .state
            .lock()
            .map_err(|_| unavailable())?
            .approvals
            .remove(approval)
            .ok_or_else(|| AppError::new("Cette demande d’accord n’est plus en attente."))?;
        let response = match option {
            "deny" => json!({ "behavior": "deny", "message": "Refusé par l’utilisateur." }),
            "allow" | "allowAlways" => {
                let mut allow = json!({ "behavior": "allow", "updatedInput": pending.input });
                if let (true, Some(suggestions)) = (option == "allowAlways", pending.suggestions) {
                    allow["updatedPermissions"] = suggestions;
                }
                allow
            }
            _ => return Err(AppError::new("Réponse d’accord inconnue.")),
        };
        self.inner.respond(&pending.request_id, response)
    }

    /// `true` : l’interruption est demandée, le résultat du tour la confirmera ; `false` : rien ne tournait.
    pub fn cancel(&self) -> AppResult<bool> {
        let (approvals, responding, sequence) = {
            let mut state = self.inner.state.lock().map_err(|_| unavailable())?;
            state.sequence += 1;
            let approvals: Vec<(String, Pending)> = state.approvals.drain().collect();
            (approvals, state.responding && !state.closed, state.sequence)
        };
        for (id, pending) in approvals {
            let _ = self.inner.respond(&pending.request_id, json!({ "behavior": "deny", "message": "Tour interrompu." }));
            self.inner.emit(HarnessEvent::ApprovalClosed { id });
        }
        if !responding {
            return Ok(false);
        }
        self.process.write(&json!({ "type": "control_request", "request_id": format!("alfred-{sequence}"), "request": { "subtype": "interrupt" } }))?;
        Ok(true)
    }

    /// Arrête une seule tâche de l’agent (commande de fond, sous-agent) par la requête de contrôle `stop_task` de
    /// Claude Code, celle de son bouton d’arrêt : le CLI tue la tâche, puis annonce sa fin (`task_notification`,
    /// `stopped`) et la signale à l’agent. Essai réel : `tests_reel::claude_taches_de_fond`.
    pub async fn stop_task(&self, task_id: &str) -> AppResult<()> {
        let (request_id, receiver) = {
            let mut state = self.inner.state.lock().map_err(|_| unavailable())?;
            if state.closed {
                return Err(AppError::new("La conversation Claude Code est fermée."));
            }
            if state.tasks.get(task_id).is_none_or(|task| task.status.finished()) {
                return Err(AppError::new("Cette tâche est déjà terminée."));
            }
            state.sequence += 1;
            let request_id = format!("alfred-stop-{}", state.sequence);
            let (sender, receiver) = tokio::sync::oneshot::channel();
            state.controls.insert(request_id.clone(), sender);
            (request_id, receiver)
        };
        let written = self.inner.write(&json!({
            "type": "control_request",
            "request_id": request_id,
            "request": { "subtype": "stop_task", "task_id": task_id },
        }));
        if let Err(error) = written {
            if let Ok(mut state) = self.inner.state.lock() {
                state.controls.remove(&request_id);
            }
            return Err(error);
        }
        match tokio::time::timeout(std::time::Duration::from_secs(10), receiver).await {
            Ok(Ok(Ok(()))) => Ok(()),
            Ok(Ok(Err(reason))) => Err(AppError::new(with_reason(
                "Claude Code n’a pas arrêté la tâche",
                Some(&super::event::redacted(&reason)),
            ))),
            Ok(Err(_)) => Err(AppError::new("Claude Code s’est arrêté.")),
            Err(_) => {
                if let Ok(mut state) = self.inner.state.lock() {
                    state.controls.remove(&request_id);
                }
                Err(AppError::new("Claude Code n’a pas répondu à la demande d’arrêt."))
            }
        }
    }

    /// Fichier de sortie d’une commande de fond, dit par le CLI.
    pub fn task_output(&self, task_id: &str) -> Option<std::path::PathBuf> {
        self.inner.state.lock().ok()?.outputs.get(task_id).cloned()
    }

    pub fn close(&self) {
        let first = self.inner.state.lock().is_ok_and(|mut state| !std::mem::replace(&mut state.closed, true));
        self.process.terminate();
        if first {
            self.inner.emit(HarnessEvent::status(SessionStatus::Closed));
        }
    }
}

// Ce que la session demande à ce harnais. `Claude::send` et non `self.send` : sur un `Arc`, la méthode du trait
// passerait avant celle du harnais.
impl super::session::Driver for Claude {
    fn send<'a>(self: Arc<Self>, text: &'a str, files: &'a [InputFile], client_id: Option<&'a str>) -> futures_util::future::BoxFuture<'a, AppResult<()>> {
        Box::pin(async move { Claude::send(&self, text, files, client_id) })
    }

    /// Claude Code prend le message entre deux étapes et poursuit sa tâche (voir `Claude::steer`).
    fn steer<'a>(self: Arc<Self>, text: &'a str, files: &'a [InputFile], client_id: Option<&'a str>) -> futures_util::future::BoxFuture<'a, AppResult<()>> {
        Box::pin(async move { Claude::steer(&self, text, files, client_id) })
    }

    fn answer<'a>(self: Arc<Self>, approval: &'a str, option: &'a str) -> futures_util::future::BoxFuture<'a, AppResult<()>> {
        Box::pin(async move { Claude::answer(&self, approval, option) })
    }

    fn cancel(self: Arc<Self>) -> futures_util::future::BoxFuture<'static, AppResult<bool>> {
        Box::pin(async move { Claude::cancel(&self) })
    }

    fn stop_task<'a>(self: Arc<Self>, task: &'a str) -> futures_util::future::BoxFuture<'a, AppResult<()>> {
        Box::pin(async move { Claude::stop_task(&self, task).await })
    }

    fn task_output(&self, task: &str) -> Option<std::path::PathBuf> {
        Claude::task_output(self, task)
    }

    fn close(self: Arc<Self>) -> futures_util::future::BoxFuture<'static, Result<(), tokio::task::JoinError>> {
        Box::pin(async move { tokio::task::spawn_blocking(move || Claude::close(&self)).await })
    }

    fn stop_now(&self) {
        Claude::close(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Réponse réelle à `initialize` (`claude` 2.1.355, 2026-12-22), réduite.
    #[test]
    fn the_catalog_gives_each_alias_its_version_and_the_exact_versions() {
        let listed = json!([
            { "value": "default", "resolvedModel": "claude-opus-5-6", "displayName": "Default (recommended)", "description": "Opus 5.6 · For complex work" },
            { "value": "opus", "resolvedModel": "claude-opus-5-6", "displayName": "Opus 5.6", "description": "For complex work", "supportedEffortLevels": ["low", "high"] },
            { "value": "claude-opus-5-5", "resolvedModel": "claude-opus-5-5", "displayName": "Opus 5.5", "description": "For complex work" },
            { "value": "claude-opus-4-8", "resolvedModel": "claude-opus-4-8", "displayName": "Opus 4.8", "overflow": true },
        ]);
        let models = catalog(&listed);
        let shown: Vec<_> = models.iter().map(|model| (model.id.as_str(), model.name.as_str(), model.alias, model.older)).collect();
        assert_eq!(
            shown,
            [
                ("default", "Opus 5.6", true, false),
                ("opus", "Opus 5.6", true, false),
                ("claude-opus-5-6", "Opus 5.6", false, false),
                ("claude-opus-5-5", "Opus 5.5", false, false),
                ("claude-opus-4-8", "Opus 4.8", false, true),
            ]
        );
        assert_eq!(models[2].efforts, ["low", "high"]);
        // CLI sans `resolvedModel` : la version écrite dans la description ; rien n’est inventé sans elle.
        let older = catalog(&json!([
            { "value": "opus", "displayName": "Opus", "description": "Opus 4.6 · Most capable" },
            { "value": "haiku", "displayName": "Haiku", "description": "Fastest" },
        ]));
        assert_eq!(older.iter().map(|model| (model.name.as_str(), model.alias)).collect::<Vec<_>>(), [("Opus 4.6", true), ("Haiku", true)]);
        assert!(catalog(&Value::Null).is_empty());
    }

    #[test]
    fn the_exact_model_drops_the_context_option_and_synthetic_messages() {
        assert_eq!(exact_model("claude-opus-5-5[1m]"), Some("claude-opus-5-5"));
        assert_eq!(exact_model("claude-opus-5-6"), Some("claude-opus-5-6"));
        assert_eq!(exact_model("<synthetic>"), None);
    }

    /// Le message porte l’identifiant du tour : Claude Code le renvoie tel quel dans son écho (`isReplay`, essai réel
    /// du 2026-11-30, `claude` 2.1.323).
    #[test]
    fn the_user_message_carries_the_turn_id_for_its_echo() {
        let turn = "11111111-2222-4333-8444-555555555555";
        let message = user_message("Bonjour", Some(turn));
        assert_eq!(message["uuid"], turn);
        assert_eq!(message["message"]["content"][0]["text"], "Bonjour");
        assert!(user_message("Bonjour", Some("pas-un-uuid")).get("uuid").is_none());
        assert!(user_message("Bonjour", None).get("uuid").is_none());
    }

    /// Page bâtie sur un skill : les CLAUDE.md de l’espace (qui importe AGENTS.md) ne se chargent pas.
    #[test]
    fn a_skill_page_does_not_load_the_space_guide() {
        let sources = |args: Vec<String>| args.windows(2).find(|pair| pair[0] == "--setting-sources").map(|pair| pair[1].clone());
        let without = claude_arguments(&ClaudeOptions { without_project: true, ..ClaudeOptions::default() }, None, None).unwrap();
        assert_eq!(sources(without).as_deref(), Some("user"));
        assert_eq!(sources(claude_arguments(&ClaudeOptions::default(), None, None).unwrap()), None);
    }

    /// Les skills d’une page se lisent sans demande, et rien d’autre : ni écriture, ni autre dossier.
    #[test]
    fn the_skills_of_a_page_are_read_without_a_prompt() {
        assert_eq!(absolute_rule("/espace/skills/meteo/"), "//espace/skills/meteo/**");
        assert_eq!(absolute_rule("C:\\Users\\a\\skills\\meteo"), "//c/Users/a/skills/meteo/**");
        let options = ClaudeOptions { read_dirs: vec!["/espace/skills/meteo".into()], ..ClaudeOptions::default() };
        let allowed: Vec<String> = claude_arguments(&options, Some(4242), None)
            .unwrap()
            .windows(2)
            .filter(|pair| pair[0] == "--allowedTools")
            .map(|pair| pair[1].clone())
            .collect();
        assert_eq!(
            allowed,
            ["Read(//espace/skills/meteo/**)", "Glob(//espace/skills/meteo/**)", "Grep(//espace/skills/meteo/**)", "Bash(alfred:*)"]
        );
    }

    /// Les dossiers accordés au module d’une page se lisent et s’écrivent sans demande ; ils restent seuls.
    #[test]
    fn the_folders_of_a_page_are_written_without_a_prompt() {
        let options = ClaudeOptions { write_dirs: vec!["/Users/a/Rapports".into()], ..ClaudeOptions::default() };
        let allowed: Vec<String> = claude_arguments(&options, None, None)
            .unwrap()
            .windows(2)
            .filter(|pair| pair[0] == "--allowedTools")
            .map(|pair| pair[1].clone())
            .collect();
        assert_eq!(
            allowed,
            ["Read(//Users/a/Rapports/**)", "Glob(//Users/a/Rapports/**)", "Grep(//Users/a/Rapports/**)", "Edit(//Users/a/Rapports/**)"]
        );
    }

    /// Conversation de page : aucun skill ni commande de Claude Code, et l’outil `Skill` refusé.
    #[test]
    fn a_page_conversation_sees_no_claude_skill() {
        let args = claude_arguments(&ClaudeOptions { without_skills: true, ..ClaudeOptions::default() }, None, None).unwrap();
        assert!(args.iter().any(|value| value == "--disable-slash-commands"), "{args:?}");
        assert!(args.windows(2).any(|pair| pair[0] == "--disallowedTools" && pair[1] == "Skill"), "{args:?}");
        // Alfred garde l’outil `Skill` (limite d’Alfred retirée le 2026-12-22) : sans fiche, rien ne lui est fermé.
        let free = claude_arguments(&ClaudeOptions::default(), None, None).unwrap();
        assert!(!free.iter().any(|value| value == "--disable-slash-commands" || value == "--disallowedTools"), "{free:?}");
    }

    /// Agent à fiche avec un seul skill coché : Claude Code le charge, et son dossier et son script passent sans demande.
    /// Les autres skills sont retirés et fermés par ses réglages (AP-102).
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
        std::fs::create_dir_all(home.join(".claude/skills/perso")).unwrap();
        let fence = crate::agents::agent_skill_fence::fence_of(crate::agents::test_skills::<dyn crate::skills::api::SkillCatalog>().as_ref(), &space, &["meteo".into()], &Some(home.clone()));
        let text = |dirs: &[std::path::PathBuf]| dirs.iter().map(|dir| dir.to_string_lossy().to_string()).collect::<Vec<_>>();
        // Comme `Claude::start` avec les options de `session::apply_agent_fence`.
        let settings = crate::agents::agent_native_skills::claude_settings(&space.root, &Some(home.clone()));
        let options = ClaudeOptions {
            given_skills: text(&fence.given),
            closed_dirs: text(&fence.closed),
            settings: settings.as_object().cloned().unwrap(),
            read_dirs: text(&fence.allowed),
            skill_commands: crate::agents::test_skills::<dyn crate::skills::api::SkillCommands>().script_commands(&fence.scripts, &space.root),
            permission_mode: Some("bypassPermissions".into()),
            ..ClaudeOptions::default()
        };
        let args = claude_arguments(&options, Some(4242), None).unwrap();
        let rules = |flag: &str| -> Vec<String> { args.windows(2).filter(|pair| pair[0] == flag).map(|pair| pair[1].clone()).collect() };
        let (allowed, denied) = (rules("--allowedTools"), rules("--disallowedTools"));
        let rule = |path: std::path::PathBuf| absolute_rule(&path.to_string_lossy());
        let skills = space.root.join("skills");
        let meteo = rule(skills.join("meteo"));
        // Une règle cite un chemin avec `/` ou, sous Windows, `\` : la recherche vaut pour les deux.
        let cites = |rule: &str, path: &str| rule.replace('\\', "/").contains(path);
        assert!(!args.iter().any(|value| value == "--disable-slash-commands"), "le skill coché resterait absent : {args:?}");
        assert!(denied.is_empty(), "les refus sont dans les réglages : {denied:?}");
        assert_eq!(rules("--plugin-dir"), text(&fence.given));
        assert_eq!(rules("--settings").len(), 1, "une seule fois : la dernière effacerait les autres");
        let settings: Value = serde_json::from_str(&rules("--settings")[0]).unwrap();
        let listed = |key: &str| -> Vec<String> { settings["permissions"][key].as_array().unwrap().iter().filter_map(Value::as_str).map(str::to_owned).collect() };
        let (closed, commands) = (listed("deny"), listed("allow"));
        assert!(closed.iter().any(|rule| rule.starts_with("Read(") && cites(rule, "skills/secret")), "{closed:?}");
        assert!(!closed.iter().any(|rule| cites(rule, "skills/meteo")), "{closed:?}");
        assert!(allowed.contains(&format!("Read({meteo})")), "{allowed:?}");
        let script = skills.join("meteo").join("scripts").join("run.py");
        // Le chemin nu ou entre guillemets : Claude Code compare la commande telle que le modèle l’écrit.
        let path = script.display().to_string();
        for form in [path.clone(), path.replace('\\', "/"), format!("'{path}'"), format!("\"{path}\"")] {
            assert!(commands.contains(&format!("Bash(python3 {form})")), "{form} : {commands:?}");
        }
        assert!(!allowed.iter().chain(&commands).any(|rule| cites(rule, "skills/secret")), "{commands:?}");
    }

    #[test]
    fn classic_skill_scripts_pass_without_a_prompt_and_nothing_else() {
        let scripts = vec!["/espace/skills/relire/scripts/relire.py".to_string()];
        let options = ClaudeOptions {
            skill_commands: crate::agents::test_skills::<dyn crate::skills::api::SkillCommands>().script_commands(&scripts, Path::new("/espace")),
            ..ClaudeOptions::default()
        };
        let args = claude_arguments(&options, Some(4242), None).unwrap();
        let allowed: Vec<&str> =
            args.windows(2).filter(|pair| pair[0] == "--allowedTools").map(|pair| pair[1].as_str()).collect();
        assert_eq!(allowed[0], "Bash(alfred:*)");
        assert!(allowed.contains(&"Bash(python3 /espace/skills/relire/scripts/relire.py *)"), "{allowed:?}");
        assert!(allowed.contains(&"Bash(python3 skills/relire/scripts/relire.py)"), "{allowed:?}");
        assert!(allowed.iter().all(|rule| *rule == "Bash(alfred:*)" || rule.contains("skills/relire/scripts/relire.py")), "{allowed:?}");
        // Sans la CLI d’Alfred (pas de conversation), aucune règle ; sans skill classique, la CLI seule.
        assert!(!claude_arguments(&options, None, None).unwrap().iter().any(|value| value == "--allowedTools"));
        let alone = claude_arguments(&ClaudeOptions::default(), Some(4242), None).unwrap();
        assert_eq!(alone.iter().filter(|value| *value == "--allowedTools").count(), 1);
    }

    #[test]
    fn claude_arguments_come_only_from_validated_options() {
        let session = claude_arguments(
            &ClaudeOptions {
                model: Some("opus".into()),
                resume: Some("7a0c1c1e-5b0e-4a51-9d0f-0a3b0c9a1f10".into()),
                ..ClaudeOptions::default()
            },
            Some(4242),
            None,
        )
        .unwrap();
        assert!(session.windows(2).any(|pair| pair == ["--permission-mode", "manual"]));
        assert!(session.windows(2).any(|pair| pair == ["--allowedTools", "Bash(alfred:*)"]), "la CLI passe sans demande");
        assert!(!session.iter().any(|value| value.contains("--mcp-config")), "plus de serveur MCP d’Alfred");
        assert!(session.iter().any(|value| value == "--replay-user-messages"), "l’écho accuse réception");

        let one_shot = claude_arguments(
            &ClaudeOptions { one_shot: true, json_schema: Some(json!({ "type": "object" })), ..ClaudeOptions::default() },
            Some(4242),
            None,
        )
        .unwrap();
        assert!(one_shot.windows(2).any(|pair| pair == ["--tools", ""]));
        assert!(!one_shot.iter().any(|value| value.contains("mcpServers")), "un appel unique n’a aucun outil");

        let sandboxed = claude_arguments(&ClaudeOptions { sandbox: true, ..ClaudeOptions::default() }, None, None).unwrap();
        assert!(sandboxed.windows(2).any(|pair| pair[0] == "--settings" && pair[1].contains("\"enabled\":true")));
        assert!(!sandboxed.iter().any(|arg| arg.contains("excludedCommands")));
        let skilled = ClaudeOptions { sandbox: true, skill_commands: vec!["python3 /skills/mails/lire.py *".into()], ..ClaudeOptions::default() };
        let skilled = claude_arguments(&skilled, None, None).unwrap();
        assert!(skilled.iter().any(|arg| arg.contains("\"excludedCommands\":[\"python3 /skills/mails/lire.py *\"]")), "{skilled:?}");
        // « Seulement dans son dossier » : tout le réseau pour un agent, le cœur seul pour une page.
        let network = |options: &StartOptions| {
            let args = claude_arguments(&claude_options(crate::agents::test_skills::<dyn crate::skills::api::SkillCommands>().as_ref(), options, Vec::new()), Some(1), None).unwrap();
            let settings = args.windows(2).find(|pair| pair[0] == "--settings").unwrap()[1].clone();
            let settings: Value = serde_json::from_str(&settings).unwrap();
            assert_eq!(settings["sandbox"]["enabled"], true);
            assert_eq!(settings["sandbox"]["allowUnsandboxedCommands"], false);
            settings["sandbox"]["network"]["allowedDomains"].clone()
        };
        let alfred = StartOptions { autonomy: Autonomy::Workspace, ..StartOptions::default() };
        assert_eq!(network(&alfred), json!(["*"]));
        let page = StartOptions { given_skills_only: true, ..alfred };
        assert_eq!(network(&page), json!(["127.0.0.1:1"]));
        assert_eq!(network(&StartOptions { fenced_agent: Some("mails".into()), ..page }), json!(["*"]));

        for invalid in [
            ClaudeOptions { model: Some("opus; rm -rf /".into()), ..ClaudeOptions::default() },
            ClaudeOptions { resume: Some("../../etc".into()), ..ClaudeOptions::default() },
            ClaudeOptions { permission_mode: Some("root".into()), ..ClaudeOptions::default() },
            ClaudeOptions { add_dirs: vec!["/dossier/absent".into()], ..ClaudeOptions::default() },
        ] {
            assert!(claude_arguments(&invalid, None, None).is_err());
        }
    }

    /// Les consignes multilignes partent par fichier : aucun argument ne porte de saut de ligne, ce qui empêcherait
    /// de lancer un `claude.cmd` sous Windows.
    #[test]
    fn instructions_go_through_a_file() {
        let options = ClaudeOptions {
            append_system_prompt: Some("Première ligne.\nDeuxième ligne.".into()),
            ..ClaudeOptions::default()
        };
        let file = Path::new("/donnees/consignes/session.md");
        let args = claude_arguments(&options, Some(4242), Some(file)).unwrap();
        assert!(args.windows(2).any(|pair| pair[0] == "--append-system-prompt-file" && pair[1] == file.to_string_lossy()));
        assert!(!args.iter().any(|value| value == "--append-system-prompt"));
        assert!(!args.iter().any(|value| value.contains('\n') || value.contains('\r')), "{args:?}");
        assert!(claude_arguments(&options, None, None).is_err(), "sans fichier, les consignes ne partent pas");
    }

    /// Les skills de l’espace s’ajoutent après le contrôle de taille (`StartOptions::validate`) : avec un long
    /// historique, ils ne doivent pas empêcher la session de s’ouvrir.
    #[test]
    fn skills_added_to_a_long_history_do_not_block_the_session() {
        let options = ClaudeOptions { append_system_prompt: Some("a".repeat(230_000)), ..ClaudeOptions::default() };
        assert!(claude_arguments(&options, None, Some(Path::new("/donnees/consignes/session.md"))).is_ok());
    }

    #[test]
    fn modes_become_permission_decisions() {
        assert_eq!(permission_mode(Autonomy::Auto), "bypassPermissions");
        assert_eq!(permission_mode(Autonomy::Strict), "manual");
        assert_eq!(permission_mode(Autonomy::Workspace), "acceptEdits");
        assert_eq!(decide("mcp__alfred__lire", Autonomy::Strict, false), Decision::Ask, "plus d’outil MCP d’Alfred autorisé d’office");
        assert_eq!(decide("Bash", Autonomy::Ask, false), Decision::Ask);
        assert_eq!(decide("Bash", Autonomy::Auto, false), Decision::Allow);
        assert!(matches!(decide("Write", Autonomy::Workspace, false), Decision::Deny(_)));
        assert!(matches!(decide("Bash", Autonomy::Ask, true), Decision::Deny(_)));
        assert!(matches!(decide("AskUserQuestion", Autonomy::Auto, false), Decision::Deny(_)));
        assert_eq!(decide("TodoWrite", Autonomy::Workspace, false), Decision::Allow);
        assert_eq!(decide("TodoWrite", Autonomy::Strict, false), Decision::Allow);
    }

    #[test]
    fn the_todo_list_becomes_the_plan_and_leaves_the_transcript() {
        use super::super::event::{PlanStatus, PlanStep};
        let input = json!({ "todos": [
            { "content": "un", "status": "completed", "activeForm": "un" },
            { "content": "deux", "status": "in_progress", "activeForm": "deux" },
            { "content": "trois", "status": "pending", "activeForm": "trois" },
        ] });
        assert_eq!(
            tool_use("t1", "TodoWrite", &input),
            ToolUse::Plan(HarnessEvent::Plan { steps: vec![
                PlanStep { text: "un".into(), status: PlanStatus::Completed },
                PlanStep { text: "deux".into(), status: PlanStatus::InProgress },
                PlanStep { text: "trois".into(), status: PlanStatus::Pending },
            ] })
        );
        assert_eq!(tool_use("t2", "TodoWrite", &json!({})), ToolUse::Hidden);
        assert_eq!(tool_use("t3", "ToolSearch", &json!({ "query": "select:TodoWrite", "max_results": 1 })), ToolUse::Hidden);
        assert!(matches!(tool_use("t4", "ToolSearch", &json!({ "query": "select:WebFetch" })), ToolUse::Activity(_)));
        assert!(matches!(tool_use("t5", "Bash", &json!({ "command": "ls" })), ToolUse::Activity(_)));
    }

    #[test]
    fn tools_are_described_in_french() {
        let grep = tool_activity("t1", "Grep", &json!({ "pattern": "TODO", "path": "src" }));
        assert_eq!(grep.title, "Recherche");
        assert_eq!(grep.detail.as_deref(), Some("TODO · src"));
        assert_eq!(tool_activity("t3", "mcp__github__create_issue", &json!({})).title, "Outil · github / create_issue");
        let card = approval_for("c", "Bash", &json!({ "command": "rm -rf build" }), false);
        assert_eq!(card.title, "Exécuter une commande");
        assert_eq!(card.detail.as_deref(), Some("rm -rf build"));
        assert_eq!(card.options.len(), 2);
    }

    /// Lignes relevées avec `claude` 2.1.323 le 2026-11-25 (commande de fond, sous-agent et sa commande).
    #[test]
    fn background_tasks_are_followed_until_they_end() {
        let mut tasks = HashMap::new();
        let started = json!({ "type": "system", "subtype": "task_started", "task_id": "bau40v0zv", "tool_use_id": "toolu_1",
            "description": "Sleep 40 seconds then echo fini", "is_backgrounded": true, "task_type": "local_bash" });
        let task = track_task(&mut tasks, &started).unwrap();
        assert_eq!((task.kind, task.background, task.status, task.stoppable), (TaskKind::Command, true, TaskStatus::Running, true));
        assert_eq!(task.title, "Sleep 40 seconds then echo fini");
        let agent = json!({ "type": "system", "subtype": "task_started", "task_id": "a9c5", "description": "Sleep 20 then reply ok",
            "subagent_type": "general-purpose", "is_backgrounded": true, "spawn_depth": 1, "task_type": "local_agent" });
        assert_eq!(track_task(&mut tasks, &agent).unwrap().kind, TaskKind::Agent);
        // La commande du sous-agent reste avec lui.
        let nested = json!({ "type": "system", "subtype": "task_started", "task_id": "bd42", "owned_by_subagent": true,
            "description": "Wait 20 seconds", "is_backgrounded": false, "parent_task_id": "a9c5", "task_type": "local_bash" });
        assert_eq!(track_task(&mut tasks, &nested), None);
        assert_eq!(track_task(&mut tasks, &json!({ "subtype": "task_notification", "task_id": "bd42", "status": "completed" })), None);
        let updated = json!({ "subtype": "task_updated", "task_id": "a9c5", "patch": { "status": "completed", "end_time": 1795596763579u64 } });
        let done = track_task(&mut tasks, &updated).unwrap();
        assert_eq!((done.status, done.ended_at), (TaskStatus::Completed, Some(1795596763579)));
        // La notification qui suit ne répète pas une fin déjà annoncée.
        assert_eq!(track_task(&mut tasks, &json!({ "subtype": "task_notification", "task_id": "a9c5", "status": "completed" })), None);
        let stopped = track_task(&mut tasks, &json!({ "subtype": "task_notification", "task_id": "bau40v0zv", "status": "stopped" })).unwrap();
        assert_eq!(stopped.status, TaskStatus::Stopped);
        assert!(tasks.is_empty());
        let foreground = json!({ "subtype": "task_started", "task_id": "f1", "description": "Build", "is_backgrounded": false, "task_type": "local_bash" });
        assert!(!track_task(&mut tasks, &foreground).unwrap().background);
        let moved = track_task(&mut tasks, &json!({ "subtype": "task_updated", "task_id": "f1", "patch": { "is_backgrounded": true } })).unwrap();
        assert!(moved.background && moved.status == TaskStatus::Running);
    }

    /// Le texte et les outils d’un sous-agent vont dans sa tâche, dans l’ordre ; son analyse et ce qu’on lui écrit restent
    /// dehors (AP-142).
    #[test]
    fn a_sub_agent_gives_its_text_and_tools_in_order() {
        let mut state = State::default();
        state.owners.insert("toolu_agent".into(), "a1".into());
        let line = |kind: &str, uuid: &str, content: Value| {
            json!({ "type": kind, "uuid": uuid, "parent_tool_use_id": "toolu_agent", "message": { "id": "msg_1", "content": content } })
        };
        let mut seen = child_events(&mut state, &line("user", "u0", json!([{ "type": "text", "text": "Ta mission" }])));
        assert!(seen.is_empty(), "{seen:?}");
        seen.extend(child_events(&mut state, &line("assistant", "u1", json!([{ "type": "thinking", "thinking": "hum" }]))));
        seen.extend(child_events(&mut state, &line("assistant", "u2", json!([{ "type": "text", "text": "Je lis." }]))));
        seen.extend(child_events(&mut state, &line("assistant", "u3", json!([{ "type": "tool_use", "id": "t1", "name": "Read", "input": { "file_path": "a.txt" } }]))));
        seen.extend(child_events(&mut state, &line("assistant", "u4", json!([{ "type": "text", "text": "Fini." }]))));
        assert!(matches!(&seen[..], [
            HarnessEvent::TaskText { task_id, item_id: first, content, replace: Some(true) },
            HarnessEvent::TaskActivity { .. },
            HarnessEvent::TaskText { item_id: second, .. },
        ] if task_id == "a1" && content == "Je lis." && first != second), "{seen:?}");
    }

    /// Jetons du tour (AP-17) : l’usage du message `result`, cache compris ; sans usage lisible, rien.
    #[test]
    fn result_usage_counts_cache_and_never_guesses() {
        let message = json!({ "type": "result", "usage": { "input_tokens": 10, "cache_creation_input_tokens": 100,
            "cache_read_input_tokens": 1000, "output_tokens": 50 } });
        assert_eq!(result_usage(&message), Some(HarnessEvent::Usage { input: 1110, output: 50 }));
        assert_eq!(result_usage(&json!({ "type": "result" })), None);
        assert_eq!(result_usage(&json!({ "usage": { "input_tokens": 3 } })), None);
    }
}
