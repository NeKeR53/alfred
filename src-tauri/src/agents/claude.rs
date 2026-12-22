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
use super::process::{unavailable, LineProcess};
use super::session::{attached_list, message_text, write_prompt, Autonomy, InputFile, Launch, Model, Sink, StartOptions};
use super::{checked_dir, command, simple_value};
use crate::error::{AppError, AppResult};

/// Liste de tâches de Claude Code : son plan, montré dans le panneau de la conversation et non dans le relevé.
const PLAN_TOOL: &str = "TodoWrite";

/// Ce que devient un appel d’outil de Claude Code.
#[derive(Debug, PartialEq)]
pub(super) enum ToolUse {
    Activity(Activity),
    /// Mise à jour du plan (`TodoWrite`).
    Plan(HarnessEvent),
    /// Appel sans intérêt pour l’utilisateur : le chargement de l’outil de plan (`ToolSearch` « select:TodoWrite »).
    Hidden,
}

pub(super) fn tool_use(id: &str, name: &str, input: &Value) -> ToolUse {
    if name == PLAN_TOOL {
        return match plan_from_todos(input) {
            Some(steps) => ToolUse::Plan(HarnessEvent::Plan { steps }),
            None => ToolUse::Hidden,
        };
    }
    if name == "ToolSearch" && input["query"].as_str().is_some_and(|query| query.contains(PLAN_TOOL)) {
        return ToolUse::Hidden;
    }
    ToolUse::Activity(tool_activity(id, name, input))
}

/// Options de lancement de Claude Code, construites par Rust depuis les options validées de la session.
#[derive(Debug, Default)]
pub(super) struct ClaudeOptions {
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Session à reprendre.
    pub resume: Option<String>,
    /// `manual`, `acceptEdits`, `bypassPermissions`, `plan`, `dontAsk`.
    pub permission_mode: Option<String>,
    pub add_dirs: Vec<String>,
    pub append_system_prompt: Option<String>,
    /// Appel unique : aucun outil, aucune demande d’autorisation, rien n’est gardé dans l’historique du CLI.
    pub one_shot: bool,
    pub json_schema: Option<Value>,
    /// Mode espace de travail : les commandes passent par le bac à sable de Claude Code, bornées au dossier.
    pub sandbox: bool,
    /// Commandes qui lancent un script d’un skill classique (`skills::script_commands`) : permises sans demande.
    pub skill_commands: Vec<String>,
    /// Ne charge pas les CLAUDE.md du dossier et de ses parents (guide de l’espace) : `--setting-sources user`.
    pub without_project: bool,
    /// Aucun skill ni commande du harnais (personnels, de plugins, du projet) : `--disable-slash-commands`, et l’outil
    /// `Skill` refusé. Les skills permis arrivent par les consignes.
    pub without_skills: bool,
    /// Alfred confie le travail (AP-45) : l’outil `Skill` est refusé, les commandes `/` de l’utilisateur restent.
    pub without_skill_tool: bool,
    /// Dossiers que l’agent lit sans demande (skills d’une conversation de page) : `Read`, `Glob`, `Grep`, sans écrire.
    pub read_dirs: Vec<String>,
    /// Dossiers où l’agent lit et écrit sans demande (dossiers accordés au module d’une page).
    pub write_dirs: Vec<String>,
    /// Dossiers refusés (skills hors de la fiche d’un agent, AP-6) : `Read`, `Edit`, `Glob`, `Grep` refusés, ce qui
    /// passe avant toute permission, en « Autonomie totale » aussi. Sous bac à sable, Claude Code ajoute les refus de
    /// lecture à ceux du système : une commande ne les lit pas non plus.
    pub denied_dirs: Vec<String>,
    /// Dossiers accordés en lecture seule par la fiche d’un agent (AP-16) : lus sans demande (`read_dirs`), `Edit`
    /// refusé (qui passe avant toute permission) et, sous bac à sable, écriture refusée aux commandes (`denyWrite`).
    pub read_only_dirs: Vec<String>,
    /// Dossiers protégés d’un agent à fiche (modules, AP-33) : `Edit` refusé et `denyWrite`, sans les ouvrir en lecture.
    pub protected_dirs: Vec<String>,
    /// Dossiers accordés en lecture et écriture par la fiche d’un agent (AP-16) : sous bac à sable, les commandes y
    /// écrivent (`allowWrite`).
    pub sandbox_write_dirs: Vec<String>,
}

/// Chemin absolu d’une règle de permission de Claude Code : `//chemin/**` depuis la racine. Un chemin Windows
/// (`C:\dossier`) s’écrit `//c/dossier/**`.
pub(in crate::agents) fn absolute_rule(dir: &str) -> String {
    let path = dir.replace('\\', "/");
    let path = path.trim_end_matches('/');
    let mut chars = path.chars();
    let path = match (chars.next(), chars.next()) {
        (Some(drive), Some(':')) if drive.is_ascii_alphabetic() => format!("/{}{}", drive.to_ascii_lowercase(), &path[2..]),
        _ => path.to_string(),
    };
    format!("//{}/**", path.trim_start_matches('/'))
}

/// Mode d’autorisation de Claude Code pour une autonomie.
pub(super) fn permission_mode(autonomy: Autonomy) -> &'static str {
    match autonomy {
        Autonomy::Auto => "bypassPermissions",
        Autonomy::Strict => "manual",
        // Les écritures dans les dossiers de travail passent ; le reste demande un accord (ou est refusé).
        Autonomy::Ask | Autonomy::Workspace => "acceptEdits",
    }
}

pub(super) fn claude_arguments(
    options: &ClaudeOptions,
    cli_port: Option<u16>,
    prompt_file: Option<&Path>,
) -> AppResult<Vec<String>> {
    let mut args: Vec<String> = ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"]
        .iter()
        .map(|value| value.to_string())
        .collect();
    if let Some(model) = &options.model {
        simple_value("modèle", model)?;
        args.extend(["--model".to_string(), model.clone()]);
    }
    if let Some(effort) = &options.effort {
        if !["low", "medium", "high", "xhigh", "max"].contains(&effort.as_str()) {
            return Err(AppError::new("Niveau d’effort inconnu."));
        }
        args.extend(["--effort".to_string(), effort.clone()]);
    }
    // La taille est contrôlée avant (`StartOptions::validate`) : la liste des skills, ajoutée ensuite par le cœur, ne
    // refuse pas une session. Le texte part par fichier : la ligne de commande ne le borne pas.
    if options.append_system_prompt.is_some() {
        let file = prompt_file.ok_or_else(|| AppError::new("Les consignes de l’agent n’ont pas pu être préparées."))?;
        args.extend(["--append-system-prompt-file".to_string(), file.to_string_lossy().to_string()]);
    }
    if options.one_shot {
        // Aucun outil, aucune question, aucune trace : une transformation bornée, en un tour.
        args.extend(
            ["--tools", "", "--strict-mcp-config", "--permission-prompts", "none", "--no-session-persistence"]
                .iter()
                .map(|value| value.to_string()),
        );
        if let Some(schema) = &options.json_schema {
            args.extend(["--json-schema".to_string(), schema.to_string()]);
        }
        return Ok(args);
    }
    // `--replay-user-messages` : le CLI renvoie chaque message reçu (`isReplay`), son accusé de réception.
    args.extend(
        ["--include-partial-messages", "--replay-user-messages", "--permission-prompt-tool", "stdio"]
            .iter()
            .map(|v| v.to_string()),
    );
    if let Some(resume) = &options.resume {
        if uuid::Uuid::parse_str(resume).is_err() {
            return Err(AppError::new("Identifiant de session Claude Code invalide."));
        }
        args.extend(["--resume".to_string(), resume.clone()]);
    }
    let mode = options.permission_mode.as_deref().unwrap_or("manual");
    if !["manual", "acceptEdits", "bypassPermissions", "plan", "dontAsk"].contains(&mode) {
        return Err(AppError::new("Mode d’autorisation inconnu."));
    }
    args.extend(["--permission-mode".to_string(), mode.to_string()]);
    if options.without_project {
        // Les CLAUDE.md du projet (celui de l’espace importe AGENTS.md) ne se chargent qu’avec la source `project` ;
        // les réglages de l’utilisateur restent.
        args.extend(["--setting-sources".to_string(), "user".to_string()]);
    }
    if options.without_skills {
        args.extend(["--disable-slash-commands".to_string(), "--disallowedTools".to_string(), "Skill".to_string()]);
    } else if options.without_skill_tool {
        args.extend(["--disallowedTools".to_string(), "Skill".to_string()]);
    }
    for dir in &options.add_dirs {
        args.extend(["--add-dir".to_string(), checked_dir(dir)?.to_string()]);
    }
    if options.sandbox {
        // Bac à sable du système (Seatbelt sous macOS) : les commandes n’écrivent que dans le dossier de travail et
        // passent sans demande ; ce qui en sortirait reste refusé. Le réseau n’y passe que par le proxy du bac à
        // sable : la CLI `alfred` le prend pour joindre le cœur, seul hôte permis (127.0.0.1, son port seul ; vérifié :
        // un autre port local reçoit 403). `excludedCommands` ne la fait pas sortir du bac à sable.
        let mut sandbox = json!({ "enabled": true, "autoAllowBashIfSandboxed": true, "allowUnsandboxedCommands": false });
        if let Some(port) = cli_port {
            sandbox["network"] = json!({ "allowedDomains": [format!("127.0.0.1:{port}")] });
        }
        // Dossiers accordés à un agent (AP-16) : les commandes écrivent dans ceux en lecture et écriture, jamais dans ceux
        // en lecture seule (`sandbox.filesystem`, Claude Code 2.1.350).
        let closed = [options.read_only_dirs.clone(), options.protected_dirs.clone()].concat();
        if !options.sandbox_write_dirs.is_empty() || !closed.is_empty() {
            sandbox["filesystem"] = json!({ "allowWrite": options.sandbox_write_dirs, "denyWrite": closed });
        }
        // Le script d’un skill permis joint son service (mails, tickets) : lancé hors du bac à sable, comme sous Codex
        // (AP-59). Vérifié avec Claude Code : sans cette liste, son réseau est coupé.
        if !options.skill_commands.is_empty() {
            sandbox["excludedCommands"] = json!(options.skill_commands);
        }
        args.extend(["--settings".to_string(), json!({ "sandbox": sandbox }).to_string()]);
    }
    let tools = |dir: &String, tools: &[&str]| -> Vec<String> {
        let rule = absolute_rule(dir);
        tools.iter().flat_map(|tool| ["--allowedTools".to_string(), format!("{tool}({rule})")]).collect()
    };
    for dir in &options.read_dirs {
        args.extend(tools(dir, &["Read", "Glob", "Grep"]));
    }
    // `Edit` vaut pour tous les outils qui écrivent un fichier (Edit, Write, NotebookEdit).
    for dir in &options.write_dirs {
        args.extend(tools(dir, &["Read", "Glob", "Grep", "Edit"]));
    }
    for dir in options.read_only_dirs.iter().chain(&options.protected_dirs) {
        args.extend(["--disallowedTools".to_string(), format!("Edit({})", absolute_rule(dir))]);
    }
    for dir in &options.denied_dirs {
        let rule = absolute_rule(dir);
        args.extend(["Read", "Glob", "Grep", "Edit"].iter().flat_map(|tool| ["--disallowedTools".to_string(), format!("{tool}({rule})")]));
    }
    if cli_port.is_some() {
        // La CLI `alfred` passe sans demande : chaque commande est vérifiée par le cœur.
        args.extend(["--allowedTools".to_string(), "Bash(alfred:*)".to_string()]);
        // Skills classiques (sans module) : leurs scripts se lancent comme hors d’Alfred. Un skill avec module n’y
        // est pas : l’agent passe par `alfred`. Rien d’autre n’est permis.
        for command in &options.skill_commands {
            args.extend(["--allowedTools".to_string(), format!("Bash({command})")]);
        }
    }
    Ok(args)
}

fn text(value: &Value) -> Option<&str> {
    value.as_str()
}

/// Activité affichée pour un appel d’outil de Claude Code.
pub(super) fn tool_activity(id: &str, name: &str, input: &Value) -> Activity {
    let path = text(&input["file_path"]).or(text(&input["path"])).or(text(&input["notebook_path"]));
    let pattern = text(&input["pattern"]);
    let running = |kind, title: &str| Activity::new(id, kind, title, ActivityStatus::Running);
    match name {
        "Bash" | "PowerShell" => running(ActivityKind::Command, "Commande").detail(text(&input["command"])).actions(vec![]),
        "Read" => running(ActivityKind::Command, "Lecture")
            .detail(path)
            .actions(vec![ActivityAction::new(ActionType::Read).with_path(path)]),
        "Glob" | "LS" => running(ActivityKind::Command, "Recherche")
            .detail(pattern.or(path))
            .actions(vec![ActivityAction::new(ActionType::ListFiles).with_path(path).with_query(pattern)]),
        "Grep" => {
            let detail = [pattern, path].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            running(ActivityKind::Command, "Recherche")
                .detail(Some(detail))
                .actions(vec![ActivityAction::new(ActionType::Search).with_query(pattern).with_path(path)])
        }
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => running(ActivityKind::File, "Modification de fichiers")
            .detail(path)
            .actions(path.map(|path| vec![ActivityAction::new(ActionType::Edit).with_path(Some(path))]).unwrap_or_default()),
        "WebSearch" | "WebFetch" => {
            running(ActivityKind::Search, "Recherche web").detail(text(&input["query"]).or(text(&input["url"])))
        }
        "Task" | "Agent" => {
            running(ActivityKind::Agent, "Agent · délégation").detail(text(&input["description"]).or(text(&input["prompt"])))
        }
        _ => {
            // Outil d’un serveur MCP de l’utilisateur (`mcp__<serveur>__<outil>`) ; Alfred passe par la CLI `alfred`.
            let title = if let Some((server, tool)) = name.strip_prefix("mcp__").and_then(|rest| rest.split_once("__")) {
                format!("Outil · {server} / {tool}")
            } else {
                format!("Outil · {name}")
            };
            running(ActivityKind::Tool, &title).detail(super::content::pretty(input))
        }
    }
}

fn result_text(content: &Value) -> Option<String> {
    match content {
        Value::String(text) => Some(text.clone()),
        Value::Array(blocks) => {
            let parts: Vec<&str> =
                blocks.iter().filter(|block| block["type"] == "text").filter_map(|block| block["text"].as_str()).collect();
            (!parts.is_empty()).then(|| parts.join("\n"))
        }
        _ => None,
    }
}

fn approval_for(id: &str, tool: &str, input: &Value, can_remember: bool) -> ApprovalRequest {
    let path = text(&input["file_path"]).or(text(&input["path"]));
    let title = match tool {
        "Bash" | "PowerShell" => "Exécuter une commande".to_string(),
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" if path.is_some() => {
            "Modifier un fichier".to_string()
        }
        "WebFetch" | "WebSearch" => "Accéder au web".to_string(),
        _ => format!("Utiliser l’outil {tool}"),
    };
    let detail = text(&input["command"]).or(path).or(text(&input["url"])).map(str::to_owned).or_else(|| super::content::pretty(input));
    let mut options = vec![ApprovalOption::new("allow", "Autoriser", OptionKind::Allow)];
    if can_remember {
        options.push(ApprovalOption::new("allowAlways", "Toujours autoriser", OptionKind::AllowAlways));
    }
    options.push(ApprovalOption::new("deny", "Refuser", OptionKind::Deny));
    ApprovalRequest { id: id.into(), title, detail, options }
}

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

/// État d’une tâche lu dans Claude Code : `completed`, `failed`, `stopped` (ou `killed` dans un `task_updated`).
fn task_status(status: &str) -> Option<TaskStatus> {
    match status {
        "running" | "pending" => Some(TaskStatus::Running),
        "completed" => Some(TaskStatus::Completed),
        "failed" => Some(TaskStatus::Failed),
        "stopped" | "killed" => Some(TaskStatus::Stopped),
        _ => None,
    }
}

/// Suit les tâches de Claude Code 2.1 (`system` : `task_started`, `task_updated`, `task_notification`) et rend la tâche
/// changée. Une commande lancée avec `run_in_background`, un sous-agent (`Agent`) et toute commande Bash sont des
/// tâches ; celles d’un sous-agent (`parent_task_id`) restent avec lui et ne sont pas suivies. Format relevé le
/// 2026-11-25 avec `claude` 2.1.323 (`tests_reel::claude_taches_de_fond`).
pub(super) fn track_task(tasks: &mut HashMap<String, AgentTask>, message: &Value) -> Option<AgentTask> {
    let id = message["task_id"].as_str()?;
    match message["subtype"].as_str()? {
        "task_started" => {
            if message["parent_task_id"].is_string() || message["owned_by_subagent"] == true {
                return None;
            }
            let kind = if message["task_type"] == "local_agent" { TaskKind::Agent } else { TaskKind::Command };
            let mut task = AgentTask::new(id, kind, message["description"].as_str().unwrap_or_default());
            task.background = message["is_backgrounded"] == true;
            task.stoppable = true;
            task.detail = message["prompt"].as_str().map(str::to_owned);
            task.item_id = message["tool_use_id"].as_str().map(str::to_owned);
            tasks.insert(id.to_owned(), task.clone());
            Some(task)
        }
        "task_updated" => {
            let patch = &message["patch"];
            let task = tasks.get_mut(id)?;
            let before = task.clone();
            if let Some(background) = patch["is_backgrounded"].as_bool() {
                task.background = background;
            }
            if let Some(status) = patch["status"].as_str().and_then(task_status).filter(|status| status.finished()) {
                if !task.status.finished() {
                    task.finish(status, patch["end_time"].as_u64());
                }
            }
            // Finie, elle attend encore son `task_notification`, qui porte le compte rendu.
            (*task != before).then(|| task.clone())
        }
        "task_notification" => {
            let mut task = tasks.remove(id)?;
            let before = task.clone();
            let status = message["status"].as_str().and_then(task_status).unwrap_or(TaskStatus::Completed);
            if !task.status.finished() {
                task.finish(if status.finished() { status } else { TaskStatus::Completed }, None);
            }
            if task.kind == TaskKind::Agent {
                task.result = message["summary"].as_str().map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned);
            }
            (task != before).then_some(task)
        }
        _ => None,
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
    granted: crate::harness_commands::Granted,
    conversation: Option<String>,
    limits: super::unattended::Limits,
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
        process.ok_or_else(unavailable)?.write(message)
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

    /// Outils d’un sous-agent, montrés dans sa tâche. Son texte et ses listes de tâches restent à lui ; son compte rendu
    /// arrive avec la fin de la tâche (`task_notification`).
    fn handle_child(&self, message: &Value) {
        let mut out = Vec::new();
        if let Ok(mut state) = self.state.lock() {
            let owner = message["parent_tool_use_id"].as_str().and_then(|id| state.owners.get(id).cloned());
            let Some(task_id) = owner else { return };
            for block in message["message"]["content"].as_array().into_iter().flatten() {
                match block["type"].as_str() {
                    Some("tool_use") => {
                        let Some(id) = block["id"].as_str() else { continue };
                        let name = block["name"].as_str().unwrap_or("outil");
                        if let ToolUse::Activity(activity) = tool_use(id, name, &block["input"]) {
                            state.child_activities.insert(id.to_owned(), (task_id.clone(), activity.clone()));
                            out.push(HarnessEvent::TaskActivity { task_id: task_id.clone(), activity });
                        }
                    }
                    Some("tool_result") => {
                        let Some(id) = block["tool_use_id"].as_str() else { continue };
                        let Some((task_id, mut activity)) = state.child_activities.remove(id) else { continue };
                        activity.content = result_text(&block["content"]).or(activity.content);
                        activity.status =
                            if block["is_error"] == true { ActivityStatus::Failed } else { ActivityStatus::Completed };
                        out.push(HarnessEvent::TaskActivity { task_id, activity });
                    }
                    _ => {}
                }
            }
        }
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

    /// Refus du cœur (`Sink::refuses`) : la raison, lue par le modèle.
    fn refused(&self, shell: crate::harness_commands::Shell, input: &Value) -> Option<String> {
        self.sink.refuses(input["command"].as_str()?, shell, Path::new(&self.cwd))
    }

    /// Envoi qui demande un accord (AP-5) : une carte, ou un refus quand personne ne peut répondre.
    fn send_decision(&self) -> Decision {
        let alone = self.conversation.as_deref().is_some_and(|conversation| super::unattended::is_run(self.sink.state(), conversation));
        if alone {
            Decision::Deny("Refusé : la fiche de cet agent demande un accord avant un envoi, et personne ne peut répondre pendant un passage. Prépare le message et dis-le dans ton compte rendu.".into())
        } else {
            Decision::Ask
        }
    }

    fn handle_control(&self, request_id: &str, request: &Value) {
        // Avant chaque commande, celles des sous-agents comprises (`COMMAND_HOOK`), même en « Autonomie totale », où rien n’est demandé.
        if request["subtype"] == "hook_callback" && request["callback_id"] == RULE_HOOK {
            let _ = self.respond(request_id, json!({ "hookSpecificOutput": { "hookEventName": "SubagentStart", "additionalContext": crate::agent_outside::RULE } }));
            return;
        }
        if request["subtype"] == "hook_callback" {
            let input = &request["input"];
            let shell = if input["tool_name"] == "PowerShell" { crate::harness_commands::Shell::PowerShell } else { crate::harness_commands::Shell::Posix };
            let decided = |decision: &str, reason: &str| json!({ "hookSpecificOutput": { "hookEventName": "PreToolUse", "permissionDecision": decision, "permissionDecisionReason": reason } });
            let command = input["tool_input"]["command"].as_str().unwrap_or_default();
            let answer = match self.refused(shell, &input["tool_input"]) {
                Some(reason) => decided("deny", &reason),
                None if self.sink.asks(command, shell) => decided("ask", "La fiche de cet agent demande un accord avant un envoi."),
                None => json!({}),
            };
            let _ = self.respond(request_id, answer);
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
            "Bash" => Some(crate::harness_commands::Shell::Posix),
            // Windows sans Git Bash : Claude Code passe par PowerShell.
            "PowerShell" => Some(crate::harness_commands::Shell::PowerShell),
            _ => None,
        };
        if let Some(reason) = shell.and_then(|shell| self.refused(shell, &input)) {
            let _ = self.respond(request_id, json!({ "behavior": "deny", "message": reason }));
            return;
        }
        let known = !self.one_shot
            && shell.zip(input["command"].as_str()).is_some_and(|(shell, command)| {
                crate::harness_commands::is_alfred_command(command, shell)
                    || !self.sink.asks(command, shell) && crate::harness_commands::is_granted_command(command, shell, &self.granted, Path::new(&self.cwd))
            });
        let sends = shell.zip(input["command"].as_str()).is_some_and(|(shell, command)| self.sink.asks(command, shell));
        let decision = match (known, sends) {
            (true, _) => Decision::Allow,
            (_, true) => self.send_decision(),
            _ => self.unattended(tool, &input),
        };
        match decision {
            Decision::Allow => {
                let _ = self.respond(request_id, json!({ "behavior": "allow", "updatedInput": input }));
            }
            Decision::Deny(message) => {
                let _ = self.respond(request_id, json!({ "behavior": "deny", "message": message }));
            }
            Decision::Ask => {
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

/// Contrôle que Claude Code demande avant chaque commande d’Alfred ou d’un de ses workers (AP-82).
const COMMAND_HOOK: &str = "alfred-commandes";
const RULE_HOOK: &str = "alfred-regle";

/// Options du CLI pour une session : `extra` s’ajoute aux dossiers ouverts (le dossier d’échange de la conversation).
/// Les dossiers accordés par la fiche d’un agent (AP-16) y entrent chacun à son niveau : ouverts (`--add-dir`), lus sans
/// demande ; écrits sans demande s’ils sont en lecture et écriture, `Edit` refusé et `denyWrite` sinon.
pub(super) fn claude_options(options: &StartOptions, extra: Vec<String>) -> ClaudeOptions {
    let mut roots = options.roots();
    let (writable, read_only): (Vec<_>, Vec<_>) = options.agent_folders.iter().partition(|folder| folder.writable);
    let text = |folders: &[&crate::agent_skill_fence::AgentFolder]| -> Vec<String> {
        folders.iter().map(|folder| folder.path.to_string_lossy().to_string()).collect()
    };
    let (writable, read_only) = (text(&writable), text(&read_only));
    for dir in writable.iter().chain(&read_only).chain(&extra) {
        if !roots.contains(dir) {
            roots.push(dir.clone());
        }
    }
    ClaudeOptions {
        model: options.model.clone(),
        effort: options.effort.clone(),
        resume: options.resume_session_id.clone(),
        permission_mode: Some(permission_mode(options.autonomy).into()),
        add_dirs: roots.into_iter().filter(|root| *root != options.cwd).collect(),
        append_system_prompt: options.instructions.clone(),
        one_shot: options.one_shot,
        json_schema: options.output_schema.clone(),
        sandbox: options.autonomy == Autonomy::Workspace,
        skill_commands: [
            crate::skills::script_commands(&options.skill_scripts, Path::new(&options.cwd)),
            crate::skills::program_commands(&options.skill_programs, &options.skill_homes),
            crate::skills::prefix_commands(&options.cli_commands),
        ]
        .concat(),
        without_project: options.without_space_guide,
        without_skills: options.given_skills_only,
        without_skill_tool: options.hands_off,
        read_dirs: [options.skill_dirs.clone(), read_only.clone()].concat(),
        write_dirs: [options.work_dirs.clone(), writable.clone()].concat(),
        denied_dirs: options.denied_dirs.clone(),
        read_only_dirs: read_only,
        protected_dirs: options.protected_dirs.clone(),
        sandbox_write_dirs: writable,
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
            if let Ok(dir) = crate::conversations::exchange_dir(&launch.state, conversation) {
                roots.push(dir.to_string_lossy().to_string());
            }
        }
        let claude = claude_options(options, roots);
        let mut command = command(&launch.program, Some(&options.cwd));
        command.args(claude_arguments(&claude, launch.token.as_ref().map(|_| launch.port), prompt.as_deref())?);
        if let Some(token) = &launch.token {
            command.envs(crate::agent_cli::harness_env(&launch.state, launch.port, token));
        }
        if !options.one_shot {
            // Claude Code 2.1 ne donne sa liste de tâches (`TodoWrite`) qu’aux anciens modèles : Alfred la demande pour
            // tous, sous sa forme d’une seule liste, plutôt que les outils `TaskCreate`/`TaskUpdate`.
            command.env("CLAUDE_CODE_ENABLE_TODO_TOOLS", "1").env("CLAUDE_CODE_ENABLE_TASKS", "0");
        }
        let inner = Arc::new(Inner {
            sink: launch.sink.clone(),
            granted: options.granted(),
            conversation: options.conversation.clone(),
            limits: super::unattended::Limits::of(options),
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
            "claude",
            move |line| reader.handle_line(line),
            move |_| {
                let process = exiting.process.lock().ok().and_then(|slot| slot.clone()).and_then(|weak| weak.upgrade());
                let reason = process.and_then(|process| process.stderr_reason());
                exiting.handle_exit(reason);
                forget();
            },
        )?;
        if let Ok(mut slot) = inner.process.lock() {
            *slot = Some(Arc::downgrade(&process));
        }
        if options.watched {
            let hooks = json!({
                "PreToolUse": [{ "matcher": "Bash|PowerShell", "hookCallbackIds": [COMMAND_HOOK] }],
                // Un sous-agent ne reçoit pas les consignes de la conversation : la règle lui est donnée à son départ (`agent_outside::RULE`).
                "SubagentStart": [{ "hookCallbackIds": [RULE_HOOK] }],
            });
            process.write(&json!({ "type": "control_request", "request_id": COMMAND_HOOK, "request": { "subtype": "initialize", "hooks": hooks } }))?;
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
        written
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
        self.process.write(&user_message(&format!("{body}{attached}"), client_id))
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

/// Identifiant exact d’un modèle déclaré par le CLI, sans l’option de contexte (`claude-opus-5-5[1m]`) que seul le message
/// `init` porte. `None` pour un message fabriqué par le CLI (`<synthetic>`).
fn exact_model(model: &str) -> Option<&str> {
    let model = model.split('[').next().unwrap_or(model).trim();
    (!model.is_empty() && !model.starts_with('<')).then_some(model)
}

/// Délai de lecture du catalogue : le CLI répond en une seconde, plus lentement sous Windows.
const CATALOG_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

/// Catalogue des modèles du compte, donné par Claude Code en réponse à `initialize` (celui de son menu `/model`) : chaque
/// alias avec la version qu’il lance aujourd’hui. Aucun modèle n’est appelé.
pub async fn models(program: &Path, cwd: &str) -> AppResult<Vec<Model>> {
    let mut args = claude_arguments(&ClaudeOptions { one_shot: true, ..ClaudeOptions::default() }, None, None)?;
    // Une lecture ne lance pas les hooks de l’utilisateur.
    args.extend(["--settings".to_string(), json!({ "disableAllHooks": true }).to_string()]);
    let mut command = command(program, Some(cwd));
    command.args(args);
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let process = LineProcess::spawn(
        &mut command,
        "claude",
        move |line| {
            if let Ok(message) = serde_json::from_str::<Value>(line) {
                if message["type"] == "control_response" {
                    let _ = sender.send(message["response"].clone());
                }
            }
        },
        |_| {},
    )?;
    let asked = process.write(&json!({ "type": "control_request", "request_id": "alfred-modeles", "request": { "subtype": "initialize" } }));
    let answer = match asked {
        Ok(()) => tokio::time::timeout(CATALOG_WAIT, receiver.recv()).await,
        Err(_) => Ok(None),
    };
    let reason = process.stderr_reason();
    process.terminate();
    let models = match answer {
        Ok(Some(response)) => catalog(&response["response"]["models"]),
        Ok(None) => return Err(AppError::new(with_reason("Claude Code n’a pas donné la liste de ses modèles", reason.as_deref()))),
        Err(_) => return Err(AppError::new("Claude Code n’a pas donné la liste de ses modèles à temps.")),
    };
    if models.is_empty() {
        return Err(AppError::new("Cette version de Claude Code ne donne pas la liste de ses modèles."));
    }
    Ok(models)
}

/// Nom avec sa version, tel que le CLI l’écrit : `displayName` (« Opus 5.6 »), ou le début de la description quand le nom
/// n’a pas de version (« Opus », « Opus 5.6 · For complex work »). Sans version écrite : le nom seul.
fn versioned_name(item: &Value) -> String {
    let versioned = |name: &&str| name.contains(|c: char| c.is_ascii_digit());
    let name = item["displayName"].as_str().unwrap_or_default().trim();
    let described = item["description"].as_str().and_then(|text| text.split_once(" · ")).map(|(start, _)| start.trim());
    Some(name).filter(versioned).or(described.filter(versioned)).unwrap_or(name).to_owned()
}

/// Modèles proposés : chaque alias, puis la version exacte qu’il lance, pour pouvoir la garder quand l’alias avance.
fn catalog(listed: &Value) -> Vec<Model> {
    let items = listed.as_array().map(Vec::as_slice).unwrap_or_default();
    let mut models: Vec<Model> = Vec::new();
    for item in items {
        let Some(id) = item["value"].as_str().filter(|id| !id.is_empty()) else { continue };
        let resolved = item["resolvedModel"].as_str().and_then(exact_model).map(str::to_owned);
        let model = Model {
            id: id.to_owned(),
            name: versioned_name(item),
            efforts: item["supportedEffortLevels"].as_array().into_iter().flatten().filter_map(|level| level.as_str().map(str::to_owned)).collect(),
            alias: resolved.as_deref().map_or(!id.contains(|c: char| c.is_ascii_digit()), |resolved| exact_model(id) != Some(resolved)),
            resolved,
            older: item["overflow"] == true,
        };
        let exact = model.resolved.clone().filter(|exact| {
            model.alias && id != "default" && !items.iter().any(|other| other["value"] == **exact) && !models.iter().any(|other| other.id == *exact)
        });
        models.push(model.clone());
        if let Some(exact) = exact {
            models.push(Model { id: exact, alias: false, ..model });
        }
    }
    models
}

/// Jetons du tour, d’après l’usage du message `result` de Claude Code (AP-17) : l’entrée compte aussi le cache (lu et
/// écrit), qui passe par le modèle ; sans champ `usage` lisible, rien n’est envoyé (jamais un zéro supposé).
fn result_usage(message: &Value) -> Option<HarnessEvent> {
    let usage = message.get("usage")?.as_object()?;
    let count = |key: &str| usage.get(key).and_then(Value::as_u64);
    let output = count("output_tokens")?;
    let input = count("input_tokens")?
        + count("cache_creation_input_tokens").unwrap_or(0)
        + count("cache_read_input_tokens").unwrap_or(0);
    Some(HarnessEvent::Usage { input, output })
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
        // Alfred confie (AP-45) : l’outil `Skill` est refusé, les commandes `/` de l’utilisateur restent.
        let alfred = claude_arguments(&ClaudeOptions { without_skill_tool: true, ..ClaudeOptions::default() }, None, None).unwrap();
        assert!(alfred.windows(2).any(|pair| pair[0] == "--disallowedTools" && pair[1] == "Skill"), "{alfred:?}");
        assert!(!alfred.iter().any(|value| value == "--disable-slash-commands"), "{alfred:?}");
        let free = claude_arguments(&ClaudeOptions::default(), None, None).unwrap();
        assert!(!free.iter().any(|value| value == "--disable-slash-commands" || value == "--disallowedTools"), "{free:?}");
    }

    /// Agent à fiche avec un seul skill permis (AP-6) : l’autre skill de l’espace et les skills personnels sont
    /// refusés par les règles, l’outil `Skill` aussi ; le dossier et le script du skill permis passent sans demande.
    #[test]
    fn an_agent_with_one_permitted_skill_is_fenced_by_the_rules() {
        let dir = tempfile::tempdir().unwrap();
        let space = crate::space::Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        for name in ["meteo", "secret"] {
            let skill = space.root.join("skills").join(name);
            std::fs::create_dir_all(skill.join("scripts")).unwrap();
            std::fs::write(skill.join("SKILL.md"), format!("---\nname: {name}\n---\n")).unwrap();
            std::fs::write(skill.join("scripts/run.py"), "print(1)\n").unwrap();
        }
        let home = dir.path().join("home");
        std::fs::create_dir_all(home.join(".claude/skills/perso")).unwrap();
        let fence = crate::agent_skill_fence::fence_of(&space, &["meteo".into()], &Some(home.clone()));
        let text = |dirs: &[std::path::PathBuf]| dirs.iter().map(|dir| dir.to_string_lossy().to_string()).collect::<Vec<_>>();
        // Comme `Claude::start` avec les options de `session::apply_agent_fence`.
        let options = ClaudeOptions {
            without_skills: true,
            read_dirs: text(&fence.allowed),
            denied_dirs: text(&fence.denied),
            skill_commands: crate::skills::script_commands(&fence.scripts, &space.root),
            permission_mode: Some("bypassPermissions".into()),
            ..ClaudeOptions::default()
        };
        let args = claude_arguments(&options, Some(4242), None).unwrap();
        let rules = |flag: &str| -> Vec<String> { args.windows(2).filter(|pair| pair[0] == flag).map(|pair| pair[1].clone()).collect() };
        let (allowed, denied) = (rules("--allowedTools"), rules("--disallowedTools"));
        let rule = |path: std::path::PathBuf| absolute_rule(&path.to_string_lossy());
        let skills = space.root.join("skills");
        let meteo = rule(skills.join("meteo"));
        let secret = rule(skills.join("secret"));
        let personal = rule(home.join(".claude").join("skills"));
        // Une règle cite un chemin avec `/` ou, sous Windows, `\` : la recherche vaut pour les deux.
        let cites = |rule: &str, path: &str| rule.replace('\\', "/").contains(path);
        assert!(args.iter().any(|value| value == "--disable-slash-commands"), "{args:?}");
        assert!(denied.contains(&"Skill".to_string()), "{denied:?}");
        for tool in ["Read", "Glob", "Grep", "Edit"] {
            assert!(denied.contains(&format!("{tool}({secret})")), "{denied:?}");
            assert!(denied.contains(&format!("{tool}({personal})")), "{denied:?}");
        }
        assert!(allowed.contains(&format!("Read({meteo})")), "{allowed:?}");
        assert!(!denied.iter().any(|rule| cites(rule, "skills/meteo")), "{denied:?}");
        let script = skills.join("meteo").join("scripts").join("run.py");
        assert!(allowed.contains(&format!("Bash(python3 {})", script.display())), "{allowed:?}");
        assert!(allowed.contains(&format!("Bash(python3 {})", script.display().to_string().replace('\\', "/"))), "{allowed:?}");
        assert!(!allowed.iter().any(|rule| cites(rule, "skills/secret")), "{allowed:?}");
    }

    #[test]
    fn classic_skill_scripts_pass_without_a_prompt_and_nothing_else() {
        let scripts = vec!["/espace/skills/relire/scripts/relire.py".to_string()];
        let options = ClaudeOptions {
            skill_commands: crate::skills::script_commands(&scripts, Path::new("/espace")),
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
        let with_cli = claude_arguments(&ClaudeOptions { sandbox: true, ..ClaudeOptions::default() }, Some(1), None).unwrap();
        assert!(with_cli.iter().any(|value| value.contains("\"allowedDomains\":[\"127.0.0.1:1\"]")), "seul le cœur est joignable");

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
