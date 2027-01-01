//! Le pilote de Codex : emprunter un `app-server`, ouvrir le fil et lui transmettre ce que la session demande.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;

use super::config::{fence_profile, process_config, session_config, shared_env, FENCE_PROFILE};
use super::conversation::Inner;
use super::generated as g;
use super::protocol::{protocol_error, typed};
use super::rpc::Rpc;
use super::shared;
use super::state::State;
use super::translation::input;
use super::utility::servers;
use crate::agents::event::{DeliveryState, HarnessEvent, SessionStatus, TaskKind};
use crate::agents::program::unavailable;
use crate::agents::session::{message_text, InputFile, Launch};
use crate::kernel::error::{AppError, AppResult};

pub struct Codex {
    pub(super) server: shared::Lease,
    pub(super) inner: Arc<Inner>,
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

// Ce que la session demande à ce harnais. `Codex::send` et non `self.send` : sur un `Arc`, la méthode du trait
// passerait avant celle du harnais.
impl crate::agents::session::Driver for Codex {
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
