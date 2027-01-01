//! Ce que le serveur envoie pour la conversation : l’état suit, l’interface est prévenue, et le travail de fond revient.

use std::sync::Arc;

use serde_json::{json, Value};

use super::background::{keep_command, keep_result, note_read, returned_message, track_child, WAKE_GRACE};
use super::conversation::Inner;
use super::generated as g;
use super::protocol::{read, typed};
use super::rpc::Rpc;
use super::state::State;
use super::translation::{activity_from_item, error_notice, input, last_usage, plan_from_update, track_tasks, turn_end};
use crate::agents::adapters::app_runtime;
use crate::agents::event::{
    with_reason, Activity, ActivityKind, ActivityStatus, AgentTask, DeliveryState, HarnessEvent, SessionStatus, TaskKind, TaskStatus,
};

impl Inner {
    pub(super) fn handle(self: &Arc<Self>, rpc: &Arc<Rpc>, message: Value) {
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
    pub(super) fn wake(self: &Arc<Self>, rpc: &Arc<Rpc>) {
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

    pub(super) fn handle_exit(&self, reason: Option<String>) {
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
