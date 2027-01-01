//! Ce que le CLI envoie, ligne à ligne : l’état de la conversation suit, et l’interface est prévenue.

use serde_json::Value;

use super::conversation::Inner;
use super::state::{Block, State};
use super::translation::{child_events, result_text, result_usage, tool_use, track_task, ToolUse};
use crate::agents::event::{
    with_reason, Activity, ActivityKind, ActivityStatus, DeliveryState, HarnessEvent, SessionStatus, TaskStatus,
};

impl Inner {
    pub(super) fn handle_line(&self, line: &str) {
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
                        task.result = crate::agents::task_output::tail(&path).ok().filter(|text| !text.trim().is_empty());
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

    pub(super) fn handle_exit(&self, reason: Option<String>) {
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
