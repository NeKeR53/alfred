//! Le pilote de Claude Code : lancer le CLI et lui transmettre ce que la session demande.

use std::sync::{Arc, Mutex};

use serde_json::json;

use super::arguments::{claude_arguments, claude_options, RULE_HOOK};
use super::conversation::Inner;
use super::state::{Pending, State};
use super::translation::user_message;
use crate::agents::adapters::process::LineProcess;
use crate::agents::event::{with_reason, HarnessEvent, SessionStatus};
use crate::agents::program::{command, unavailable};
use crate::agents::session::{attached_list, message_text, write_prompt, write_settings, InputFile, Launch};
use crate::kernel::error::{AppError, AppResult};

pub struct Claude {
    pub(super) process: Arc<LineProcess>,
    pub(super) inner: Arc<Inner>,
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
            limits: crate::agents::unattended::Limits::of(options),
            own: crate::agents::own_folders::OwnFolders::of(options),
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
        .map_err(|error| crate::agents::program::not_launched("claude", error))?;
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
                Some(&crate::agents::event::redacted(&reason)),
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
impl crate::agents::session::Driver for Claude {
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
