//! Ce que dit l’`app-server`, traduit en événements d’Alfred.

use std::collections::HashMap;

use serde::Serialize;
use serde_json::{json, Value};

use super::generated as g;
use crate::agents::content::{content_files, image_data_url, is_document, pretty, readable};
use crate::agents::event::{ActionType, Activity, ActivityAction, ActivityKind, ActivityStatus, AgentTask, PlanStatus, PlanStep, TaskKind, TaskStatus};
use crate::agents::session::{attached_list, InputFile};

/// Erreur annoncée par Codex (`error`), lue dans le JSON brut : chaque version de Codex y ajoute des champs
/// (`codexErrorInfo`, `misalignment`…) que le type généré refusait, et l’échec se perdait.
pub(super) struct ErrorNotice {
    pub(super) message: String,
    pub(super) turn: String,
    pub(super) will_retry: bool,
}

pub(super) fn error_notice(params: &Value) -> Option<ErrorNotice> {
    let message = params["error"]["message"].as_str().or(params["message"].as_str())?.trim().to_owned();
    Some(ErrorNotice {
        message,
        turn: params["turnId"].as_str().unwrap_or_default().to_owned(),
        will_retry: params["willRetry"].as_bool().unwrap_or(false),
    })
}

/// Fin de tour (`turn/completed`) lue dans le JSON brut : son identifiant, et le motif d’un échec (vide s’il n’est
/// pas connu). Une fin illisible termine quand même le tour, sans quoi la conversation resterait figée.
pub(super) fn turn_end(params: &Value) -> (Option<String>, Option<String>) {
    let turn = &params["turn"];
    let reason = turn["error"]["message"].as_str().map(str::to_owned);
    let failed = turn["status"] == "failed" || reason.is_some();
    (turn["id"].as_str().map(str::to_owned), failed.then(|| reason.unwrap_or_default()))
}

/// Entrée d’un tour : les images partent en `localImage`, les autres fichiers sont cités par leur chemin.
pub(super) fn input(text: &str, files: &[InputFile]) -> Value {
    let others: Vec<&InputFile> = files.iter().filter(|file| !file.is_image()).collect();
    let mut items = vec![json!({ "type": "text", "text": format!("{text}{}", attached_list(&others)), "text_elements": [] })];
    items.extend(files.iter().filter(|file| file.is_image()).map(|file| json!({ "type": "localImage", "path": file.path })));
    Value::Array(items)
}

/// Lignes ajoutées et retirées : un diff unifié pour une modification, le contenu entier pour un ajout ou un retrait.
pub(super) fn change_counts(change: &g::FileUpdateChange) -> (u32, u32) {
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

pub(super) fn status_text(status: &impl Serialize) -> String {
    serde_json::to_value(status).ok().and_then(|value| value.as_str().map(str::to_owned)).unwrap_or_default()
}

pub(super) fn activity_status(status: &str, completed: bool) -> ActivityStatus {
    match status {
        "failed" | "declined" | "interrupted" => ActivityStatus::Failed,
        "completed" => ActivityStatus::Completed,
        _ if completed => ActivityStatus::Completed,
        _ => ActivityStatus::Running,
    }
}

/// Activité affichée pour un élément du fil ; `None` pour un message (il passe par le texte) ou un élément muet.
/// Plan de `turn/plan/updated` (outil `update_plan` de Codex) : `{ plan: [{ step, status }] }`.
pub(in crate::agents) fn plan_from_update(params: &Value) -> Option<Vec<PlanStep>> {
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

pub(in crate::agents) fn activity_from_item(item: &g::ThreadItem, completed: bool) -> Option<Activity> {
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
pub(super) fn task_status(status: &str) -> TaskStatus {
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
pub(in crate::agents) fn track_tasks(tasks: &mut HashMap<String, AgentTask>, item: &g::ThreadItem, completed: bool) -> Vec<AgentTask> {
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

/// Accord d’un outil MCP, sous les deux formes de Codex : question à choix, ou formulaire. `None` : autre demande.
pub(super) fn mcp_approval(method: &str, params: &Value) -> Option<Value> {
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

/// Jetons du dernier appel du modèle, dans `thread/tokenUsage/updated` (`tokenUsage.last` : `inputTokens`, cache
/// compris, et `outputTokens`, raisonnement compris). Un champ manquant : rien, jamais un zéro supposé.
pub(super) fn last_usage(params: &Value) -> Option<(u64, u64)> {
    let last = &params["tokenUsage"]["last"];
    Some((last["inputTokens"].as_u64()?, last["outputTokens"].as_u64()?))
}
