//! Le pilote d’OpenCode : emprunter un serveur, ouvrir la session et lui transmettre ce qu’elle demande.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use serde_json::json;
use tokio::sync::{watch, Mutex};

use super::conversation::OpenCode;
use super::enclosed::{enclosed, session_environment};
use super::events::{resync, watch_events};
use super::generated::types;
use super::mapping::{ExecutionEnd, CLIENT_ID_METADATA};
use super::opening::open_session;
use super::pool;
use super::protocol::{api_error, body, tolerant, typed};
use super::state::State;
use crate::agents::event::{HarnessEvent, SessionStatus};
use crate::agents::session::{message_text, Autonomy, InputFile, Launch};
use crate::kernel::error::{AppError, AppResult};

/// Attente de la fin de l’exécution précédente avant d’envoyer une nouvelle demande.
pub(super) const PREVIOUS_RUN_WAIT: Duration = Duration::from_secs(20);
/// Attente de la confirmation d’une interruption.
pub(super) const INTERRUPT_WAIT: Duration = Duration::from_secs(3);
/// Veille d’une conversation fermée avec un travail de fond (`stay_asleep`) : au plus, entre deux lectures, et nombre
/// de lectures calmes de suite qui la terminent.
pub(super) const WAKE_WAIT: Duration = Duration::from_secs(3);
pub(super) const WAKE_POLL: Duration = Duration::from_millis(100);
pub(super) const WAKE_QUIET: u32 = 3;

impl OpenCode {
    pub fn session_id(&self) -> String {
        self.id.clone()
    }

    pub async fn start(launch: Launch) -> AppResult<Arc<Self>> {
        let options = &launch.options;
        launch.sink.emit(HarnessEvent::status(SessionStatus::Connecting));
        // Réglages du processus : les conversations qui ont les mêmes partagent leur serveur.
        let mut flags = Vec::new();
        if options.without_space_guide {
            // OpenCode cherche AGENTS.md et CLAUDE.md du dossier vers ses parents, sauf sans configuration de projet.
            flags.push("OPENCODE_DISABLE_PROJECT_CONFIG");
        }
        if options.given_skills_only {
            // Les skills de ~/.claude/skills ne se chargent pas ; les autres sont refusés par la règle `skill`.
            flags.push("OPENCODE_DISABLE_CLAUDE_CODE_SKILLS");
        }
        let dir = launch.state.data_dir.join("opencode");
        // Agent à fiche (AP-6), et toute conversation en « Seulement dans son dossier » : un serveur à lui, dans son bac à
        // sable. Les règles d’OpenCode ne bornent pas une commande.
        let fenced = options.fenced_agent.is_some() || options.autonomy == Autonomy::Workspace;
        let enclosed = if fenced && !options.one_shot { enclosed(&launch, &dir)? } else { None };
        let environment = session_environment(&launch, enclosed.as_ref().map(|enclosed| enclosed.runtime.temp.as_path()))?;
        let mut server = pool::borrow(&launch.program, &dir, flags.clone(), &options.given_skills, enclosed.as_ref()).await?;
        let mut opened = open_session(&server, &launch, &environment).await;
        // Réglage refusé par un serveur lancé il y a un moment : un compte ajouté depuis peut lui manquer. Un serveur
        // neuf tranche ; les conversations en cours gardent l’ancien.
        if server.reused && opened.as_ref().is_err_and(|error| error.detail.is_some()) {
            server.retire();
            server = pool::borrow(&launch.program, &dir, flags, &options.given_skills, enclosed.as_ref()).await?;
            opened = open_session(&server, &launch, &environment).await;
        }
        let id = opened?;
        let session = Arc::new(Self {
            server,
            id,
            cwd: options.cwd.clone(),
            environment,
            sink: launch.sink.clone(),
            autonomy: options.autonomy,
            one_shot: options.one_shot,
            conversation: options.conversation.clone(),
            limits: crate::agents::unattended::Limits::of(options),
            options: StdMutex::new(options.clone()),
            tools: launch.token.is_some(),
            running: watch::channel(false).0,
            send_lock: Mutex::new(()),
            state: StdMutex::new(State::default()),
            stopped: AtomicBool::new(false),
        });
        if let Err(error) = watch_events(Arc::downgrade(&session), launch.on_exit()).await {
            session.stopped.store(true, Ordering::SeqCst);
            return Err(error);
        }
        session.emit(HarnessEvent::Session { session_id: session.id.clone() });
        session.emit(HarnessEvent::status(SessionStatus::Ready));
        Ok(session)
    }

    /// Interrompt un seul sous-agent : sa session. OpenCode n’arrête pas une commande de fond seule.
    pub async fn stop_task(&self, task: &str) -> AppResult<()> {
        if !self.state.lock().is_ok_and(|state| state.tasks.stoppable(task)) {
            return Err(AppError::new("Cette tâche ne s’arrête pas seule, ou elle est déjà terminée."));
        }
        self.server.api.session_interrupt(&typed(task)?, None).await.map_err(api_error)?;
        Ok(())
    }

    /// Fichier de sortie d’une commande de fond.
    pub fn task_output(&self, task: &str) -> Option<std::path::PathBuf> {
        self.state.lock().ok()?.tasks.output(task)
    }

    pub async fn send(self: &Arc<Self>, text: &str, files: &[InputFile], client_id: Option<&str>) -> AppResult<()> {
        let text = message_text(text, files);
        if text.is_empty() {
            return Ok(());
        }
        let _sending = self.send_lock.lock().await;
        // OpenCode glisserait cette demande dans l’exécution en cours : on attend sa fin, qui terminerait sinon ce tour.
        let mut running = self.running.subscribe();
        let idle = tokio::time::timeout(PREVIOUS_RUN_WAIT, running.wait_for(|running| !running))
            .await
            .is_ok_and(|ended| ended.is_ok());
        if !idle {
            return Err(AppError::new("OpenCode prépare déjà une réponse dans cette session."));
        }
        self.prompt(&text, files, client_id, false).await
    }

    /// Glisse un message dans l’exécution en cours : OpenCode le donne au modèle entre deux étapes, et la même exécution
    /// se poursuit ; sa fin clôt le tour du message orienté. Hors exécution, c’est un envoi ordinaire.
    pub async fn steer(self: &Arc<Self>, text: &str, files: &[InputFile], client_id: Option<&str>) -> AppResult<()> {
        let text = message_text(text, files);
        if text.is_empty() {
            return Ok(());
        }
        if !*self.running.borrow() {
            return self.send(&text, files, client_id).await;
        }
        let _sending = self.send_lock.lock().await;
        if !*self.running.borrow() {
            return Err(AppError::new("OpenCode ne prépare plus de réponse à orienter."));
        }
        self.prompt(&text, files, client_id, true).await
    }

    /// `POST /api/session/{id}/prompt` : la demande entre dans la boîte de réception d’OpenCode.
    async fn prompt(self: &Arc<Self>, text: &str, files: &[InputFile], client_id: Option<&str>, steer: bool) -> AppResult<()> {
        let files = files
            .iter()
            .map(|file| {
                let uri = url::Url::from_file_path(&file.path)
                    .map_err(|_| AppError::new("Le fichier joint doit être désigné par un chemin absolu."))?;
                Ok(json!({ "uri": uri.to_string(), "name": file.name }))
            })
            .collect::<AppResult<Vec<_>>>()?;
        let mut prompt = json!({ "text": text, "files": files, "delivery": "steer" });
        if let Some(client_id) = client_id {
            prompt["metadata"] = json!({ CLIENT_ID_METADATA: client_id });
        }
        let prompt: types::SessionPromptBody = body(prompt)?;
        // Un message orienté arrivé juste après la fin de l’exécution en ouvre une nouvelle : sa fin doit terminer
        // son tour (`finish` ne dit la fin qu’une fois, d’une exécution en cours).
        let started = !self.running.send_replace(true);
        if started {
            // Un rattrapage qui partirait du message précédent lirait la fin de son exécution, et clorait celle-ci.
            if let Ok(mut state) = self.state.lock() {
                state.user_message_id = None;
            }
            self.emit(HarnessEvent::status(SessionStatus::Responding));
        }
        match tolerant(self.server.api.session_prompt(&self.opencode_id()?, &prompt).await) {
            Ok(message) => {
                let mut missed = false;
                if let (Ok(mut state), Some(id)) = (self.state.lock(), message["data"]["id"].as_str()) {
                    // Un message orienté ne remplace pas le point de départ d’un rattrapage : celui de l’exécution.
                    if !steer || state.user_message_id.is_none() {
                        state.user_message_id = Some(id.to_owned());
                    }
                    missed = std::mem::take(&mut state.missed);
                }
                if missed {
                    crate::kernel::blocking::spawn(resync(self.clone()));
                }
                Ok(())
            }
            Err(error) => {
                // L’échec remonte à l’appelant, qui termine le tour en erreur (ou interrompt pour un message orienté).
                // Une exécution que cette demande ouvrait n’a pas commencé.
                if started {
                    self.running.send_replace(false);
                }
                Err(api_error(*error))
            }
        }
    }

    pub async fn answer(&self, approval: &str, option: &str) -> AppResult<()> {
        let asker = self.state.lock().ok().and_then(|state| state.permissions.get(approval).cloned());
        let asker = asker
            .filter(|_| ["once", "always", "reject"].contains(&option))
            .ok_or_else(|| AppError::new("Cette demande d’accord n’est plus en attente."))?;
        self.reply(&asker, approval, option).await
    }

    /// Ce serveur ne répond plus : les prochaines conversations en lancent un neuf, les autres gardent le leur.
    pub fn set_aside(&self) {
        self.server.retire();
    }

    /// Interrompt l’exécution en cours. `true` : OpenCode l’a confirmé, la session prend un autre message ; `false` :
    /// rien ne tournait. Une erreur dit qu’il ne l’a pas confirmé : la session est à fermer.
    pub async fn cancel(&self) -> AppResult<bool> {
        if !*self.running.borrow() {
            return Ok(false);
        }
        self.server.api.session_interrupt(&self.opencode_id()?, None).await.map_err(api_error)?;
        // `session.execution.interrupted` termine normalement le tour ; sans lui (flux coupé), il est clos ici.
        let mut running = self.running.subscribe();
        let ended = tokio::time::timeout(INTERRUPT_WAIT, running.wait_for(|running| !running))
            .await
            .is_ok_and(|ended| ended.is_ok());
        if !ended {
            self.finish(ExecutionEnd::Interrupted);
            return Err(AppError::new("OpenCode n’a pas confirmé l’arrêt de sa réponse."));
        }
        Ok(true)
    }

    /// Ferme la conversation. Son serveur sert peut-être à d’autres : seul ce qu’elle a lancé s’arrête.
    pub async fn close(&self) {
        if self.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Ok(id) = self.opencode_id() {
            if *self.running.borrow() {
                let _ = self.server.api.session_interrupt(&id, None).await;
            }
            if self.stop_background().await {
                self.stay_asleep().await;
            }
            // Un appel unique n’a pas sa place dans l’historique d’OpenCode.
            if self.one_shot {
                let _ = self.server.api.session_remove(&id).await;
            }
        }
        self.running.send_replace(false);
        self.emit(HarnessEvent::status(SessionStatus::Closed));
    }

    /// Arrête les sous-agents et les commandes de fond de la conversation ; vrai s’il y en avait.
    async fn stop_background(&self) -> bool {
        let api = &self.server.api;
        let mut stopped = false;
        let children = self.state.lock().map(|state| state.tasks.running_sessions()).unwrap_or_default();
        for child in children {
            if let Ok(child) = typed(&child) {
                stopped |= api.session_interrupt(&child, None).await.is_ok();
            }
        }
        let Ok(shells) = tolerant(api.shell_list(Some(&self.cwd)).await) else { return stopped };
        for shell in shells["data"].as_array().into_iter().flatten() {
            if !shell["metadata"]["sessionID"].as_str().is_some_and(|session| self.owns(session)) {
                continue;
            }
            if let Some(Ok(id)) = shell["id"].as_str().map(typed) {
                stopped |= api.shell_remove(&id, Some(&self.cwd)).await.is_ok();
            }
        }
        stopped
    }

    /// OpenCode annonce au modèle la fin d’un travail de fond, même tué, et relance pour cela la session : une
    /// conversation fermée travaillerait sans personne. Chaque réveil est interrompu, jusqu’au calme.
    async fn stay_asleep(&self) {
        let deadline = tokio::time::Instant::now() + WAKE_WAIT;
        let mut quiet = 0;
        while quiet < WAKE_QUIET && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(WAKE_POLL).await;
            let Ok(active) = tolerant(self.server.api.session_active().await) else { return };
            let awake: Vec<&String> =
                active["data"].as_object().into_iter().flatten().map(|(id, _)| id).filter(|id| self.owns(id)).collect();
            quiet = if awake.is_empty() { quiet + 1 } else { 0 };
            for id in awake {
                if let Ok(id) = typed(id) {
                    let _ = self.server.api.session_interrupt(&id, None).await;
                }
            }
        }
    }

    /// Arrêt immédiat, à la fermeture d’Alfred : le serveur s’arrête avec toutes ses conversations.
    pub fn stop_now(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        self.server.stop();
    }
}

/// Arrête aussi les serveurs que plus aucune conversation n’emprunte.
pub fn shutdown() {
    pool::shutdown();
}

#[cfg(test)]
pub use super::pool::addresses;

// Ce que la session demande à ce harnais. `OpenCode::send` et non `self.send` : sur un `Arc`, la méthode du trait
// passerait avant celle du harnais.
impl crate::agents::session::Driver for OpenCode {
    fn session_id(&self) -> Option<String> {
        Some(OpenCode::session_id(self))
    }

    fn send<'a>(self: Arc<Self>, text: &'a str, files: &'a [InputFile], client_id: Option<&'a str>) -> futures_util::future::BoxFuture<'a, AppResult<()>> {
        Box::pin(async move { OpenCode::send(&self, text, files, client_id).await })
    }

    /// OpenCode le donne au modèle entre deux étapes de l’exécution en cours (voir `OpenCode::steer`).
    fn steer<'a>(self: Arc<Self>, text: &'a str, files: &'a [InputFile], client_id: Option<&'a str>) -> futures_util::future::BoxFuture<'a, AppResult<()>> {
        Box::pin(async move { OpenCode::steer(&self, text, files, client_id).await })
    }

    fn answer<'a>(self: Arc<Self>, approval: &'a str, option: &'a str) -> futures_util::future::BoxFuture<'a, AppResult<()>> {
        Box::pin(async move { OpenCode::answer(&self, approval, option).await })
    }

    fn cancel(self: Arc<Self>) -> futures_util::future::BoxFuture<'static, AppResult<bool>> {
        Box::pin(async move { OpenCode::cancel(&self).await })
    }

    fn set_aside(&self) {
        OpenCode::set_aside(self);
    }

    fn stop_task<'a>(self: Arc<Self>, task: &'a str) -> futures_util::future::BoxFuture<'a, AppResult<()>> {
        Box::pin(async move { OpenCode::stop_task(&self, task).await })
    }

    fn task_output(&self, task: &str) -> Option<PathBuf> {
        OpenCode::task_output(self, task)
    }

    fn close(self: Arc<Self>) -> futures_util::future::BoxFuture<'static, Result<(), tokio::task::JoinError>> {
        Box::pin(async move {
            OpenCode::close(&self).await;
            Ok(())
        })
    }

    fn stop_now(&self) {
        OpenCode::stop_now(self);
    }
}
