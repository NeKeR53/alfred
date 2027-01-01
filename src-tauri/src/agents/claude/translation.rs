//! Ce que dit Claude Code, traduit en événements d’Alfred : outils, activités, travaux de fond.

use std::collections::HashMap;

use serde_json::{json, Value};

use super::state::State;
use crate::agents::event::{
    plan_from_todos, ActionType, Activity, ActivityAction, ActivityKind, ActivityStatus, AgentTask, ApprovalOption, ApprovalRequest,
    HarnessEvent, OptionKind, TaskKind, TaskStatus,
};

/// Liste de tâches de Claude Code : son plan, montré dans le panneau de la conversation et non dans le relevé.
pub(super) const PLAN_TOOL: &str = "TodoWrite";

/// Ce que devient un appel d’outil de Claude Code.
#[derive(Debug, PartialEq)]
pub(in crate::agents) enum ToolUse {
    Activity(Activity),
    /// Mise à jour du plan (`TodoWrite`).
    Plan(HarnessEvent),
    /// Appel sans intérêt pour l’utilisateur : le chargement de l’outil de plan (`ToolSearch` « select:TodoWrite »).
    Hidden,
}

pub(in crate::agents) fn tool_use(id: &str, name: &str, input: &Value) -> ToolUse {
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

pub(super) fn text(value: &Value) -> Option<&str> {
    value.as_str()
}

/// Activité affichée pour un appel d’outil de Claude Code.
pub(in crate::agents) fn tool_activity(id: &str, name: &str, input: &Value) -> Activity {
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
            running(ActivityKind::Tool, &title).detail(crate::agents::content::pretty(input))
        }
    }
}

pub(super) fn result_text(content: &Value) -> Option<String> {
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

pub(super) fn approval_for(id: &str, tool: &str, input: &Value, can_remember: bool) -> ApprovalRequest {
    let path = text(&input["file_path"]).or(text(&input["path"]));
    let title = match tool {
        "Bash" | "PowerShell" => "Exécuter une commande".to_string(),
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" if path.is_some() => {
            "Modifier un fichier".to_string()
        }
        "WebFetch" | "WebSearch" => "Accéder au web".to_string(),
        _ => format!("Utiliser l’outil {tool}"),
    };
    let detail = text(&input["command"]).or(path).or(text(&input["url"])).map(str::to_owned).or_else(|| crate::agents::content::pretty(input));
    let mut options = vec![ApprovalOption::new("allow", "Autoriser", OptionKind::Allow)];
    if can_remember {
        options.push(ApprovalOption::new("allowAlways", "Toujours autoriser", OptionKind::AllowAlways));
    }
    options.push(ApprovalOption::new("deny", "Refuser", OptionKind::Deny));
    ApprovalRequest { id: id.into(), title, detail, options, in_pill: false }
}

/// État d’une tâche lu dans Claude Code : `completed`, `failed`, `stopped` (ou `killed` dans un `task_updated`).
pub(super) fn task_status(status: &str) -> Option<TaskStatus> {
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
pub(in crate::agents) fn track_task(tasks: &mut HashMap<String, AgentTask>, message: &Value) -> Option<AgentTask> {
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

/// Outils et texte d’un sous-agent, montrés dans sa tâche (AP-142). Son analyse et ses listes de tâches restent à lui ;
/// son compte rendu arrive avec la fin de la tâche (`task_notification`).
pub(super) fn child_events(state: &mut State, message: &Value) -> Vec<HarnessEvent> {
    let mut out = Vec::new();
    let owner = message["parent_tool_use_id"].as_str().and_then(|id| state.owners.get(id).cloned());
    let Some(task_id) = owner else { return out };
    for (index, block) in message["message"]["content"].as_array().into_iter().flatten().enumerate() {
        match block["type"].as_str() {
            // Claude Code écrit un message par bloc, sous le même `message.id` : le `uuid` de la ligne les sépare.
            Some("text") if message["type"] == "assistant" => {
                let text = block["text"].as_str().unwrap_or_default();
                let id = message["uuid"].as_str().or_else(|| message["message"]["id"].as_str()).unwrap_or_default();
                if !text.trim().is_empty() {
                    out.push(HarnessEvent::task_text(task_id.clone(), format!("{id}-{index}"), text, true));
                }
            }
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
    out
}

/// Jetons du tour, d’après l’usage du message `result` de Claude Code (AP-17) : l’entrée compte aussi le cache (lu et
/// écrit), qui passe par le modèle ; sans champ `usage` lisible, rien n’est envoyé (jamais un zéro supposé).
pub(super) fn result_usage(message: &Value) -> Option<HarnessEvent> {
    let usage = message.get("usage")?.as_object()?;
    let count = |key: &str| usage.get(key).and_then(Value::as_u64);
    let output = count("output_tokens")?;
    let input = count("input_tokens")?
        + count("cache_creation_input_tokens").unwrap_or(0)
        + count("cache_read_input_tokens").unwrap_or(0);
    Some(HarnessEvent::Usage { input, output })
}

/// Message de l’utilisateur écrit sur l’entrée du CLI. Son `uuid` est l’identifiant du tour d’Alfred : Claude Code le
/// renvoie dans son écho (`--replay-user-messages`), qui accuse réception de ce tour-là. Un identifiant qui n’est pas
/// un UUID n’est pas transmis.
pub(super) fn user_message(text: &str, client_id: Option<&str>) -> Value {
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

/// Identifiant exact d’un modèle déclaré par le CLI, sans l’option de contexte (`claude-opus-5-5[1m]`) que seul le message
/// `init` porte. `None` pour un message fabriqué par le CLI (`<synthetic>`).
pub(super) fn exact_model(model: &str) -> Option<&str> {
    let model = model.split('[').next().unwrap_or(model).trim();
    (!model.is_empty() && !model.starts_with('<')).then_some(model)
}
