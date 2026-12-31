//! OpenCode : `opencode serve` privé (API v2, HTTP + SSE), piloté par le client généré depuis l’OpenAPI vendu
//! (`generated.rs`, voir `src-tauri/codegen`). Repris de OneApp (ADR 0022). Les conversations partagent un serveur
//! (`pool.rs`) ; le jeton de la CLI `alfred`, propre à chacune, est donné à sa session (`session.environment`), et à
//! celles de ses sous-agents.
//!
//! - Le mot de passe du serveur, le jeton d’appairage et le jeton des outils restent dans ce module.
//! - Chaque demande passe par la boîte de réception d’OpenCode : `session.inbox.enqueued` en accuse réception,
//!   `session.inbox.delivered` dit que le modèle la prend (événements `delivery`). Une demande ordinaire ne part qu’à la
//!   fin de l’exécution précédente ; `steer` en glisse une dans l’exécution en cours (`delivery: "steer"`), que le
//!   modèle prend entre deux étapes. La file d’attente reste celle de l’interface.
//! - `/api/event` est volatil et sans identifiant SSE : après une reconnexion ou un trou dans le `seq` durable, ce
//!   qui a été manqué est relu par `session.message.list`.

#[rustfmt::skip]
#[allow(clippy::all)]
pub(in crate::agents) mod generated;
pub(crate) mod enclosure;
mod mapping;
mod pool;
mod tasks;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex, Weak};
use std::time::Duration;

use futures_util::StreamExt;
use generated::types;
use mapping::{ExecutionEnd, LiveMapper, ServerEvent, SseDecoder, CLIENT_ID_METADATA};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use tokio::sync::{watch, Mutex};

#[cfg(windows)]
use super::adapters::{enclosure_windows, opencode_program as program};
use super::adapters::opencode_server::{unavailable, Server};
use super::adapters::{app_runtime, folders as disk, programs};
use super::event::{DeliveryState, HarnessEvent, SessionStatus};
use super::session::{message_text, Autonomy, InputFile, Launch, Model, Sink, StartOptions};
use crate::agents::agent_skill_fence::AgentFolder;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;
use enclosure::{Enclosure, Runtime};
use pool::Enclosed;

/// Attente de la fin de l’exécution précédente avant d’envoyer une nouvelle demande.
const PREVIOUS_RUN_WAIT: Duration = Duration::from_secs(20);
/// Attente de la confirmation d’une interruption.
const INTERRUPT_WAIT: Duration = Duration::from_secs(3);
/// Veille d’une conversation fermée avec un travail de fond (`stay_asleep`) : au plus, entre deux lectures, et nombre
/// de lectures calmes de suite qui la terminent.
const WAKE_WAIT: Duration = Duration::from_secs(3);
const WAKE_POLL: Duration = Duration::from_millis(100);
const WAKE_QUIET: u32 = 3;
/// Sous-agents d’une conversation reprise qui reçoivent son environnement.
const MAX_DESCENDANTS: usize = 200;
const INSTRUCTIONS_KEY: &str = "alfred";
/// Entrée de l’historique rejoué dans une session neuve.
const HISTORY_KEY: &str = "alfred-history";

fn typed<T: DeserializeOwned>(value: &str) -> AppResult<T> {
    serde_json::from_value(Value::from(value)).map_err(|_| AppError::new("Identifiant OpenCode invalide."))
}

fn body<T: DeserializeOwned>(value: Value) -> AppResult<T> {
    serde_json::from_value(value).map_err(|error| {
        log::warn!("demande OpenCode refusée par les types du protocole : {error}");
        AppError::new("La demande OpenCode est invalide.")
    })
}

fn json_of(value: &impl serde::Serialize) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

/// Réponse réussie, en JSON. Chaque version d’OpenCode ajoute des champs (`time.busy` en 2.4), que les types générés
/// refusent : le corps reçu est alors lu tel quel, au lieu de passer pour un serveur muet. Un corps d’erreur en objet
/// JSON est toujours lu comme une erreur : un objet refusé par les types vient donc d’une réponse réussie. L’erreur
/// du client généré pèse plus de 130 octets : elle est rendue dans une boîte.
fn tolerant<T: serde::Serialize, E>(
    result: Result<progenitor_client::ResponseValue<T>, generated::Error<E>>,
) -> Result<Value, Box<generated::Error<E>>> {
    match result {
        Ok(response) => Ok(json_of(&response.into_inner())),
        Err(generated::Error::InvalidResponsePayload(bytes, error)) => match serde_json::from_slice::<Value>(&bytes) {
            Ok(value) if value.is_object() => {
                log::debug!("réponse OpenCode hors des types du protocole, lue telle quelle : {error}");
                Ok(value)
            }
            _ => Err(Box::new(generated::Error::InvalidResponsePayload(bytes, error))),
        },
        Err(error) => Err(Box::new(error)),
    }
}

/// Erreur d’API rendue lisible sans transmettre le corps brut de la réponse.
fn api_error<E>(error: generated::Error<E>) -> AppError {
    match error.status().map(|status| status.as_u16()) {
        Some(404) => AppError::new("La session OpenCode est introuvable."),
        Some(400 | 422) => AppError::new("OpenCode a refusé la demande d’Alfred."),
        _ => unavailable(),
    }
}

/// Réglage de la conversation refusé (modèle, niveau de raisonnement) : une session neuve n’y changerait rien. Le
/// détail `{ "kind": "settings" }` dit à l’interface de ne pas retenter sans la reprise : le message est aussitôt
/// « non envoyé », au lieu d’attendre deux fois le chargement des modèles (22 s).
fn settings_error(message: &str) -> AppError {
    AppError { message: message.into(), detail: Some(json!({ "kind": "settings" })) }
}

/// Lecture et écriture permises dans le dossier d’échange de la conversation.
fn exchange_rule(dir: &str) -> Value {
    json!({ "action": "external_directory", "resource": format!("{}/*", dir.trim_end_matches('/')), "effect": "allow" })
}

/// Dossiers d’une session, lecture seule ou lecture-écriture.
fn folders(dirs: &[String], writable: bool) -> Vec<AgentFolder> {
    dirs.iter().map(|dir| AgentFolder { path: PathBuf::from(dir), writable }).collect()
}

/// Conversation de page : aucun skill d’OpenCode (outil `skill`, tous les noms ; OpenCode le retire de la liste des
/// outils), ceux du module arrivent par les consignes. Agent à fiche : l’outil ne montre et n’ouvre que les skills cochés
/// (AP-102). Alfred garde les siens.
fn skill_rules_of(options: &StartOptions) -> Vec<Value> {
    if options.given_skills_only {
        crate::agents::agent_native_skills::opencode_rules(&options.given_skills)
    } else {
        Vec::new()
    }
}

fn rule(action: &str, effect: &str) -> Value {
    json!({ "action": action, "resource": "*", "effect": effect })
}

/// Outils qui écrivent, lancent une commande ou sortent du dossier : refusés à un appel unique.
const WRITING_TOOLS: &[&str] = &["edit", "write", "shell", "external_directory", "webfetch", "websearch", "subagent", "task"];

/// Règles d’autorisation propres à la session. OpenCode applique la dernière règle qui correspond, après celles de
/// son agent, qui autorisent tout par défaut. Jamais de refus global « * » : il couperait aussi l’accès au fournisseur
/// du modèle.
pub(super) fn permissions(autonomy: Autonomy, one_shot: bool, tools: bool) -> Vec<Value> {
    let mut rules: Vec<Value> = if one_shot {
        WRITING_TOOLS.iter().map(|action| rule(action, "deny")).collect()
    } else {
        match autonomy {
            Autonomy::Auto => Vec::new(),
            Autonomy::Strict => ["edit", "write", "shell", "external_directory"].iter().map(|action| rule(action, "ask")).collect(),
            Autonomy::Ask => vec![rule("external_directory", "ask")],
            // Dans son dossier, tout passe sans demande ; ce qui en sort est refusé.
            Autonomy::Workspace => vec![rule("external_directory", "deny")],
        }
    };
    if tools {
        // La CLI `alfred` passe sans demande : chaque commande est vérifiée par le cœur.
        for resource in ["alfred", "alfred *"] {
            rules.push(json!({ "action": "shell", "resource": resource, "effect": "allow" }));
        }
    }
    rules
}


/// Skills classiques (sans module) : leurs scripts se lancent sans demande, comme hors d’Alfred. Un skill avec module
/// n’y est pas : l’agent passe par `alfred`.
pub(super) fn skill_rules(commands: &dyn crate::skills::api::SkillCommands, scripts: &[String], cwd: &Path) -> Vec<Value> {
    commands
        .script_commands(scripts, cwd)
        .into_iter()
        .map(|command| json!({ "action": "shell", "resource": command, "effect": "allow" }))
        .collect()
}

#[derive(Default)]
struct State {
    mapper: LiveMapper,
    last_seq: Option<i64>,
    /// Message de l’utilisateur de la demande en cours : point de départ d’un rattrapage.
    user_message_id: Option<String>,
    /// Un trou s’est vu avant que la demande en cours ait son message : le rattrapage attend de le connaître.
    missed: bool,
    /// Demandes d’accord en attente, et la session qui les pose (la conversation ou un sous-agent).
    permissions: HashMap<String, String>,
    tasks: tasks::Tasks,
}

pub struct OpenCode {
    server: pool::Lease,
    id: String,
    cwd: String,
    /// Environnement des commandes de la conversation, donné aussi à chacun de ses sous-agents.
    environment: types::SessionEnvironmentBody,
    sink: Sink,
    autonomy: Autonomy,
    conversation: Option<String>,
    limits: crate::agents::unattended::Limits,
    /// Réglages de la session. `agent_folders` suit la fiche : un dossier ajouté pendant le tour sert tout de suite.
    options: StdMutex<StartOptions>,
    /// La session a la CLI `alfred`.
    tools: bool,
    /// Le cœur voit chaque commande.
    one_shot: bool,
    running: watch::Sender<bool>,
    send_lock: Mutex<()>,
    state: StdMutex<State>,
    stopped: AtomicBool,
}

impl OpenCode {
    fn emit(&self, event: HarnessEvent) {
        self.sink.emit(event);
    }

    fn opencode_id(&self) -> AppResult<types::SessionId> {
        typed(&self.id)
    }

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

    fn handle_event(self: &Arc<Self>, event: &ServerEvent) {
        let mut gap = false;
        let mapped = {
            let Ok(mut state) = self.state.lock() else { return };
            if let Some(seq) = event.seq {
                gap = state.last_seq.is_some_and(|last| seq > last + 1);
                state.last_seq = Some(state.last_seq.map_or(seq, |last| last.max(seq)));
            }
            if event.kind == "permission.asked" {
                Vec::new()
            } else {
                state.mapper.map(event)
            }
        };
        // Exécution qu’OpenCode lance lui-même, au retour d’un sous-agent : sans cela, `finish` ignorait sa fin et la
        // réponse restait « en cours » (AP-138).
        if event.kind == "session.execution.started" && !self.running.send_replace(true) {
            if let Ok(mut state) = self.state.lock() {
                state.user_message_id = None;
            }
            self.emit(HarnessEvent::status(SessionStatus::Responding));
        }
        for mapped in mapped {
            self.emit(mapped);
        }
        if event.kind == "permission.asked" {
            self.on_permission(&event.data);
        } else if event.kind == "permission.replied" {
            if let (Ok(mut state), Some(id)) = (self.state.lock(), event.data["requestID"].as_str()) {
                if state.permissions.remove(id).is_some() {
                    self.emit(HarnessEvent::ApprovalClosed { id: id.to_owned() });
                }
            }
        } else if let Some(end) = ExecutionEnd::from_event(&event.kind, &event.data) {
            self.finish(end);
        }
        if gap {
            app_runtime::spawn(resync(self.clone()));
        }
    }

    /// Événement hors de la conversation : session d’un sous-agent, commande de fond.
    fn handle_side_event(self: &Arc<Self>, event: &ServerEvent) {
        let (events, child) = match self.state.lock() {
            Ok(mut state) => {
                let events = state.tasks.map(&self.id, event);
                (events, event.session_id.as_deref().is_some_and(|session| state.tasks.owns(session)))
            }
            Err(_) => return,
        };
        for event in events {
            self.emit(event);
        }
        // Une session fille n’hérite pas de l’environnement : sans lui, la CLI `alfred` de ce sous-agent n’aurait pas
        // de jeton. Sa première commande attend la réponse du modèle, donc arrive après.
        if event.kind == "session.created" {
            if let Some(child) = event.data["sessionID"].as_str().filter(|child| self.owns(child)).map(str::to_owned) {
                let session = self.clone();
                crate::kernel::blocking::spawn(async move {
                    if let Err(error) = give_environment(&session.server, &child, &session.environment).await {
                        log::warn!("environnement d’un sous-agent OpenCode : {}", error.message);
                    }
                });
            }
        }
        // La demande d’accord d’un sous-agent attend une réponse comme celles de la conversation.
        if child && event.kind == "permission.asked" {
            self.on_permission(&event.data);
        } else if child && event.kind == "permission.replied" {
            if let (Ok(mut state), Some(id)) = (self.state.lock(), event.data["requestID"].as_str()) {
                if state.permissions.remove(id).is_some() {
                    self.emit(HarnessEvent::ApprovalClosed { id: id.to_owned() });
                }
            }
        }
    }

    fn owns(&self, session: &str) -> bool {
        session == self.id || self.state.lock().is_ok_and(|state| state.tasks.owns(session))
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

    /// Fin de l’exécution en cours : une seule fois, même si le direct et un rattrapage la voient.
    fn finish(&self, end: ExecutionEnd) {
        if !self.running.send_replace(false) {
            return;
        }
        let pending: Vec<String> =
            // Un sous-agent de fond survit au tour : ses demandes attendent encore.
            self.state
                .lock()
                .map(|mut state| state.permissions.extract_if(|_, asker| *asker == self.id).map(|(id, _)| id).collect())
                .unwrap_or_default();
        for id in pending {
            self.emit(HarnessEvent::ApprovalClosed { id });
        }
        if let ExecutionEnd::Failed(message) = end {
            self.emit(HarnessEvent::error(super::event::with_reason("OpenCode n’a pas pu terminer sa réponse", Some(&message))));
        }
        self.emit(HarnessEvent::status(SessionStatus::Idle));
    }

    /// Une demande d’accord. Un dossier de la fiche, le dossier principal et l’espace sont déjà accordés : la demande passe,
    /// quelle que soit la raison d’OpenCode (`.env`, lien, dossier ajouté depuis l’ouverture).
    fn on_permission(self: &Arc<Self>, data: &Value) {
        let file = matches!(data["action"].as_str(), Some("read" | "external_directory" | "edit" | "write" | "patch" | "apply_patch"));
        if self.one_shot || !file || !matches!(self.autonomy, Autonomy::Ask | Autonomy::Workspace) {
            return self.settle(data);
        }
        let (session, data) = (self.clone(), data.clone());
        crate::kernel::blocking::spawn(async move {
            let (Some(id), asker) = (data["id"].as_str(), data["sessionID"].as_str().unwrap_or(&session.id)) else { return };
            if session.already_granted(&data, asker).await {
                if let Err(error) = session.decide(asker, id, "once", None).await {
                    log::warn!("OpenCode : accord d’un dossier déjà donné non transmis : {}", error.message);
                }
            // Interrompue pendant la vérification : plus personne n’attend cette carte.
            } else if asker != session.id || *session.running.borrow() {
                session.settle(&data);
            }
        });
    }

    /// Tous les chemins demandés sont-ils dans le dossier principal, l’espace ou un dossier de la fiche, lue à l’instant ?
    async fn already_granted(self: &Arc<Self>, data: &Value, asker: &str) -> bool {
        let Some(paths) = asked_paths(data, &self.cwd) else { return false };
        let write = !matches!(data["action"].as_str(), Some("read" | "external_directory"));
        let Ok(known) = self.options.lock().map(|options| options.clone()) else { return false };
        let (sink, tools, own) = (self.sink.clone(), self.tools, asker == self.id);
        let checked = tokio::task::spawn_blocking(move || {
            let mut options = known.clone();
            if let Some(agent) = &options.fenced_agent {
                options.agent_folders = crate::agents::agent_folders::fence_folders(sink.state(), agent);
                // Un sous-agent garde ses règles : un dossier ajouté en lecture seule s’y écrirait.
                options.agent_folders.retain(|folder| own || folder.writable || known.agent_folders.contains(folder));
            }
            let mut granted: Vec<AgentFolder> = homes(&options).into_iter().map(|path| AgentFolder { path, writable: true }).collect();
            granted.extend(folders(&options.skill_dirs, false));
            granted.extend(options.agent_folders.iter().cloned());
            granted.extend(folders(&options.work_dirs, true));
            if !paths.iter().all(|path| enclosure::covers(&granted, path, write)) {
                return None;
            }
            // La fiche a changé depuis l’ouverture : la session prend ses nouvelles règles avant de poursuivre.
            let changed = own && options.agent_folders != known.agent_folders;
            Some(changed.then(|| (session_rules(sink.state(), &options, tools), options)))
        });
        match checked.await {
            Ok(Some(None)) => true,
            Ok(Some(Some((rules, options)))) => {
                let (Ok(id), Ok(update)) = (self.opencode_id(), body(json!({ "permissions": rules }))) else { return false };
                if let Err(error) = self.server.api.session_update(&id, &update).await.map_err(api_error) {
                    log::warn!("OpenCode : dossiers de la fiche non mis à jour : {}", error.message);
                    return false;
                }
                if let Ok(mut known) = self.options.lock() {
                    *known = options;
                }
                true
            }
            Ok(None) | Err(_) => false,
        }
    }

    /// Une demande ou un refus se lit d’un coup d’œil dans le journal : quoi, où, quel mode, quels dossiers.
    fn log_permission(&self, data: &Value, decision: &str) {
        let granted = self.options.lock().map(|options| {
            let level = |folder: &AgentFolder| format!("{} ({})", folder.path.display(), if folder.writable { "écriture" } else { "lecture" });
            options.agent_folders.iter().map(level).collect::<Vec<_>>().join(", ")
        });
        let resources = data["resources"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join(", ");
        log::warn!(
            "OpenCode, {decision} : {} sur {} | mode {:?} | dossier principal {} | dossiers de la fiche : {}",
            data["action"].as_str().unwrap_or("outil"),
            resources.chars().take(400).collect::<String>(),
            self.autonomy,
            self.cwd,
            granted.ok().filter(|granted| !granted.is_empty()).unwrap_or_else(|| "aucun".into()),
        );
    }

    fn settle(self: &Arc<Self>, data: &Value) {
        let Some(request) = mapping::permission_request(data) else { return };
        let asker = data["sessionID"].as_str().unwrap_or(&self.id).to_owned();
        let shell = matches!(data["action"].as_str(), Some("shell" | "bash"));
        // Passage d’automatisation : personne ne répond à une carte, le cœur répond (AP-68).
        let (decision, reason) = match self.unattended(data) {
            Some(Ok(())) => (Some("once"), None),
            Some(Err(reason)) => (Some("reject"), Some(reason)),
            None => match (self.one_shot, self.autonomy) {
                (false, Autonomy::Ask | Autonomy::Workspace) if shell && self.sink.watched() => (Some("once"), None),
                (true, _) | (_, Autonomy::Workspace) => (Some("reject"), None),
                (_, Autonomy::Auto) => (Some("once"), None),
                _ => (None, None),
            },
        };
        match decision {
            Some(decision) => {
                if decision == "reject" {
                    self.log_permission(data, "refus");
                }
                let session = self.clone();
                app_runtime::spawn(async move {
                    let _ = session.decide(&asker, &request.id, decision, reason).await;
                });
            }
            None => {
                let fresh = self.state.lock().map(|mut state| state.permissions.insert(request.id.clone(), asker).is_none()).unwrap_or(false);
                if fresh {
                    self.log_permission(data, "carte d’accord");
                    self.emit(HarnessEvent::Approval { request });
                }
            }
        }
    }

    /// Réponse du cœur à une demande d’accord dans un passage d’automatisation ; `None` : quelqu’un peut répondre.
    fn unattended(&self, data: &Value) -> Option<Result<(), String>> {
        use crate::agents::unattended::{answer, Request};
        if self.one_shot {
            return None;
        }
        // `external_directory` cite un dossier et son contenu (`/chemin/*`).
        let resources: Vec<String> = data["resources"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|resource| resource.as_str().map(|text| text.trim_end_matches('*').trim_end_matches(['/', '\\'])))
            .map(|text| if Path::new(text).is_absolute() { text.to_owned() } else { Path::new(&self.cwd).join(text).to_string_lossy().to_string() })
            .collect();
        let command = data["resources"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join("\n");
        let action = data["action"].as_str().unwrap_or("outil");
        let request = match action {
            "shell" | "bash" => Request::Command { command: &command, cwd: Path::new(&self.cwd) },
            "edit" | "write" | "patch" | "apply_patch" => Request::Write(&resources),
            "external_directory" | "read" | "glob" | "grep" => Request::Read(&resources),
            action => Request::Other(action),
        };
        answer(self.sink.state(), self.conversation.as_deref(), self.autonomy, &self.limits, request)
    }

    async fn reply(&self, session: &str, id: &str, decision: &str) -> AppResult<()> {
        self.decide(session, id, decision, None).await
    }

    /// Répond à une demande d’accord ; `reason` va à l’agent avec un refus.
    async fn decide(&self, session: &str, id: &str, decision: &str, reason: Option<String>) -> AppResult<()> {
        let mut reply = json!({ "decision": decision });
        if let Some(reason) = reason {
            reply["message"] = json!(reason);
        }
        let reply: types::SessionPermissionReplyBody = body(reply)?;
        self.server.api.session_permission_reply(&typed(session)?, &typed(id)?, &reply).await.map_err(api_error)?;
        if let Ok(mut state) = self.state.lock() {
            state.permissions.remove(id);
        }
        Ok(())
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
pub use pool::addresses;

/// Clôture d’une conversation et bac à sable de son serveur. `None` sous Windows pour un agent sans mode limité : les
/// règles de session bornent alors les outils d’OpenCode, pas ses commandes.
fn enclosed(launch: &Launch, server_dir: &Path) -> AppResult<Option<Enclosed>> {
    let options = &launch.options;
    // « Seulement dans son dossier » : l’agent n’écrit que là où sa fiche le dit. « Toujours demander » : chaque écriture
    // et chaque commande a sa carte (`permissions`) ; le bac à sable, posé au lancement, la rendrait sans effet. Hors du
    // premier, il écrit comme Alfred, et le bac à sable ne garde que ses dossiers en lecture seule (AP-68) et les skills
    // non cochés (AP-102). Le jeton restreint de Windows ne sait pas faire cela : les règles de session y restent seules.
    let open = options.autonomy != Autonomy::Workspace;
    if open && cfg!(windows) {
        return Ok(None);
    }
    // Un skill coché peut écrire chez lui (son cache, son environnement) quand l’agent n’est pas borné.
    let mut granted = if open { Vec::new() } else { folders(&options.skill_dirs, false) };
    granted.extend(options.agent_folders.iter().cloned());
    granted.extend(folders(&options.work_dirs, true));
    // Sous Windows, le bac à sable ferme aussi la lecture hors de ses dossiers : sans fiche, Alfred garde celle de ses skills.
    if cfg!(windows) && options.fenced_agent.is_none() {
        granted.extend(folders(&options.skill_homes, false));
    }
    // Les dossiers d’échange des conversations : la capture d’écran d’une page y arrive, et l’agent la relit.
    granted.push(AgentFolder { path: launch.state.data_dir.join("echanges"), writable: true });
    let (agent, cwd) = (options.fenced_agent.clone(), PathBuf::from(&options.cwd));
    let closed = options.closed_dirs.iter().map(PathBuf::from).collect();
    // Liens résolus sur le disque : le fil d’exécution est cédé aux autres tâches.
    crate::kernel::blocking::run(|| {
        // Créé avant d’être résolu : un chemin absent garde ses liens, et le bac à sable le fermerait au serveur.
        disk::create_now(server_dir)?;
        let mut enclosure = Enclosure { agent: String::new(), cwd, folders: granted, denied: closed, open }.normalized();
        // Sans fiche, un nom par clôture : sous Windows, ouvrir une conversation dans un dossier retire à ce nom les accès
        // des autres dossiers.
        enclosure.agent = agent.unwrap_or_else(|| format!("alfred-{}", enclosure.key()));
        let key = enclosure.key();
        let mut writable = vec![enclosure::real(server_dir)];
        writable.extend(enclosure::opencode_dirs(&crate::kernel::layout::home_dir()).iter().map(|dir| enclosure::real(dir)));
        #[cfg(not(windows))]
        let (program, programs) = (launch.program.clone(), launch.program.parent().map(enclosure::real).into_iter().collect());
        // Windows : le vrai programme derrière le raccourci de l’installateur, et la CLI `alfred` (l’exécutable d’Alfred
        // et son script), qui tourne aussi sous le jeton de l’agent.
        #[cfg(windows)]
        let (program, programs) = {
            let target = program::target(&launch.program);
            let mut programs = program::folders(&launch.program, &target);
            programs.extend(programs::own_folder().into_iter().chain(launch.state.port::<dyn crate::kernel::contracts::app::AlfredCli>().install(&launch.state).ok()));
            programs.retain(|dir| !program::open_to_all(dir));
            (target, programs)
        };
        let runtime = Runtime { writable, programs, temp: enclosure::real(server_dir).join("tmp").join(&key) };
        let sandbox = enclosure::sandbox(&enclosure, &runtime)?;
        // Windows : les accès du SID de l’agent, posés avant le serveur ; un dossier indispensable qui ne peut pas être
        // accordé arrête l’ouverture et le dit, un dossier de la fiche non.
        #[cfg(windows)]
        if let Some(enclosure::Sandbox::Restricted { agent }) = &sandbox {
            for dir in runtime.writable.iter().chain([&runtime.temp]) {
                disk::create_now(dir)?;
            }
            let noted = server_dir.join("enclos").join(format!("{}.json", enclosure::agent_sid(agent)));
            let given: Vec<PathBuf> = options.agent_folders.iter().map(|folder| enclosure::real(&folder.path)).filter(|dir| *dir != enclosure.cwd).collect();
            enclosure_windows::prepare(&noted, agent, &enclosure.acl_plan(&runtime), &given).map_err(AppError::new)?;
        }
        Ok(sandbox.map(|sandbox| Enclosed { key, program, sandbox, runtime }))
    })
}

/// Le serveur n’a pas démarré : ce qui s’est passé, et ce qu’OpenCode en a dit. `code` : `None` s’il tournait encore,
/// `Some(None)` s’il a été tué.
pub(in crate::agents) fn not_started(code: Option<Option<i64>>, said: &str) -> AppError {
    let reason = match code {
        None => crate::kernel::i18n::fr("aucune réponse en 30 secondes").to_string(),
        Some(None) => crate::kernel::i18n::fr("arrêté par le système").to_string(),
        // Codes NTSTATUS de Windows : lisibles en hexadécimal.
        Some(Some(code)) => {
            let code = if code > 0xFFFF { format!("0x{code:08X}") } else { code.to_string() };
            crate::kernel::i18n::fr(format!("arrêté avec le code {code}"))
        }
    };
    if said.is_empty() {
        return AppError::new(format!("OpenCode n’a pas démarré son serveur local : {reason}."));
    }
    AppError::new(format!("OpenCode n’a pas démarré son serveur local : {reason}. OpenCode dit : {said}"))
}

/// Environnement des commandes d’une conversation : celui d’Alfred, avec la CLI `alfred` et son jeton. Il remplace
/// celui du serveur, dont le mot de passe reste ainsi hors de portée des commandes de l’agent. Dans un bac à sable,
/// `temp` remplace le dossier temporaire, seul où une commande écrit hors des dossiers accordés.
fn session_environment(launch: &Launch, temp: Option<&Path>) -> AppResult<types::SessionEnvironmentBody> {
    let mut variables: serde_json::Map<String, Value> =
        programs::environment().into_iter().map(|(name, value)| (name, Value::from(value))).collect();
    let mut set = |name: &str, value: String| {
        // Sous Windows, les noms ignorent la casse : `Path` et `PATH` sont la même variable.
        variables.retain(|known, _| if cfg!(windows) { !known.eq_ignore_ascii_case(name) } else { known != name });
        variables.insert(name.to_owned(), Value::from(value));
    };
    set("PATH", super::search_path().to_owned());
    if let Some(temp) = temp {
        for name in ["TMPDIR", "TEMP", "TMP"] {
            set(name, temp.to_string_lossy().to_string());
        }
        // zsh écrit le texte d’un `<<'EOF'` à `TMPPREFIX` (`/tmp/zsh` d’office), sans regarder `TMPDIR`.
        set("TMPPREFIX", temp.join("zsh").to_string_lossy().to_string());
    }
    if let Some(token) = &launch.token {
        for (name, value) in launch.state.port::<dyn crate::kernel::contracts::app::AlfredCli>().harness_env(&launch.state, launch.port, token) {
            set(name, value);
        }
    }
    body(json!({ "variables": variables }))
}

async fn give_environment(server: &Server, session: &str, environment: &types::SessionEnvironmentBody) -> AppResult<()> {
    server.api.session_environment(&typed(session)?, environment).await.map_err(api_error)?;
    Ok(())
}

/// Sessions des sous-agents d’une conversation reprise, petits-enfants compris : le serveur ne garde leur
/// environnement que pendant sa vie, et l’agent peut poursuivre l’un d’eux.
async fn descendants(server: &Server, session: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut next = vec![session.to_owned()];
    while let Some(parent) = next.pop().filter(|_| found.len() < MAX_DESCENDANTS) {
        let Ok(parent) = typed::<types::SessionId>(&parent) else { continue };
        let parent = types::SessionListParentId::SessionId(parent);
        let page = server.api.session_list(None, None, None, Some("100"), None, Some(&parent), None, None, None).await;
        let Ok(page) = tolerant(page) else { continue };
        for child in page["data"].as_array().into_iter().flatten().filter_map(|child| child["id"].as_str()) {
            found.push(child.to_owned());
            next.push(child.to_owned());
        }
    }
    found
}

/// Règles d’autorisation d’une session, de la plus large à la plus précise : OpenCode applique la dernière qui correspond.
fn session_rules(state: &AppState, options: &StartOptions, tools: bool) -> Vec<Value> {
    let mut rules = permissions(options.autonomy, options.one_shot, tools);
    if options.watched {
        rules.insert(0, rule("shell", "ask"));
    }
    if tools && !options.one_shot {
        let commands = state.port::<dyn crate::skills::api::SkillCommands>();
        rules.extend(skill_rules(commands.as_ref(), &options.skill_scripts, Path::new(&options.cwd)));
        rules.extend(
            crate::skills::api::prefix_commands(&options.cli_commands)
                .into_iter()
                .chain(commands.program_commands(&options.skill_programs, &options.skill_homes))
                .map(|command| json!({ "action": "shell", "resource": command, "effect": "allow" })),
        );
    }
    let cwd = Path::new(&options.cwd);
    // Le dossier principal et l’espace d’abord : un dossier plus précis en lecture seule garde sa règle.
    if !options.one_shot {
        rules.extend(enclosure::home_rules(&homes(options), cwd));
    }
    // Skills d’une conversation de page ou d’agent : leurs dossiers se lisent sans demande, sans y écrire ; les dossiers
    // accordés au module ou par la fiche se lisent, et s’écrivent selon leur mode.
    rules.extend(enclosure::folder_rules(&folders(&options.skill_dirs, false), cwd));
    // Le chemin que l’utilisateur a donné (un lien, un lecteur monté) vaut le vrai dossier.
    let mut granted = options.agent_folders.clone();
    granted.extend(options.fenced_agent.iter().flat_map(|agent| crate::agents::agent_folders::as_given(state, agent)));
    rules.extend(enclosure::folder_rules(&granted, cwd));
    rules.extend(enclosure::folder_rules(&folders(&options.work_dirs, true), cwd));
    // Le dossier d’échange de la conversation (le sien seul) : OpenCode relit ses captures (`alfred page_screenshot`)
    // sans carte d’accord. Dernière règle : elle passe avant le refus du mode espace de travail.
    if let (Some(conversation), false) = (&options.conversation, options.one_shot) {
        if let Ok(dir) = crate::agents::conversations::exchange_dir(state, conversation) {
            rules.push(exchange_rule(&dir.to_string_lossy()));
        }
    }
    // Dernières règles : rien ne les rouvre.
    rules.extend(enclosure::closed_rules(&options.closed_dirs.iter().map(PathBuf::from).collect::<Vec<_>>(), cwd));
    rules.extend(skill_rules_of(options));
    rules.extend(crate::agents::agent_native_tools::opencode_rules(&options.removed));
    rules
}

/// Dossiers où la session est chez elle : son dossier principal, et l’espace, sauf en « Seulement dans son dossier ».
fn homes(options: &StartOptions) -> Vec<PathBuf> {
    let space = options.space_dir.as_ref().filter(|_| options.autonomy != Autonomy::Workspace);
    std::iter::once(&options.cwd).chain(space).map(PathBuf::from).collect()
}

/// Chemins cités par une demande d’accord (`/chemin/*` pour un dossier) ; `None` : OpenCode ne dit pas lequel.
fn asked_paths(data: &Value, cwd: &str) -> Option<Vec<PathBuf>> {
    let resources = data["resources"].as_array().filter(|resources| !resources.is_empty())?;
    resources
        .iter()
        .map(|resource| {
            let text = resource.as_str().filter(|text| *text != "*")?;
            let text = text.strip_suffix("/*").or(text.strip_suffix("\\*")).unwrap_or(text);
            // La racine d’un disque garde sa barre : `C:` seul désigne un autre dossier.
            let text = if text.is_empty() || text.ends_with(':') { format!("{text}/") } else { text.to_owned() };
            Some(Path::new(cwd).join(text))
        })
        .collect()
}

/// Crée ou reprend la session OpenCode ; rend son identifiant.
async fn open_session(
    server: &Server,
    launch: &Launch,
    environment: &types::SessionEnvironmentBody,
) -> AppResult<String> {
    let options = &launch.options;
    let api = &server.api;
    let model_ref = match &options.model {
        Some(model) => {
            let (provider, id) = model
                .split_once('/')
                .filter(|(provider, id)| !provider.is_empty() && !id.is_empty())
                .ok_or_else(|| settings_error("Le modèle OpenCode doit être de la forme fournisseur/modèle."))?;
            let models = models_on(server, &options.cwd, Some((provider, id))).await?;
            let found = models
                .iter()
                .find(|candidate| candidate["providerID"] == provider && candidate["id"] == id)
                .ok_or_else(|| settings_error("Ce modèle n’est plus disponible dans OpenCode. Choisissez-en un autre."))?;
            if let Some(effort) = &options.effort {
                let available =
                    found["variants"].as_array().into_iter().flatten().any(|variant| variant["id"] == effort.as_str());
                if !available {
                    return Err(settings_error("Ce niveau de raisonnement n’est plus disponible pour le modèle OpenCode."));
                }
            }
            Some(json!({ "providerID": provider, "id": id, "variant": options.effort }))
        }
        None => None,
    };
    // Disque et base : le fil d’exécution est cédé aux autres tâches.
    let rules = crate::kernel::blocking::run(|| session_rules(&launch.state, options, launch.token.is_some()));
    let id = match &options.resume_session_id {
        Some(resumed) => {
            // Reprise : l’historique reste dans OpenCode ; la politique et le modèle courants remplacent les anciens.
            let id: types::SessionId = typed(resumed)?;
            let existing = tolerant(api.session_get(&id).await).map_err(|error| api_error(*error))?;
            api.session_update(&id, &body(json!({ "permissions": rules }))?).await.map_err(api_error)?;
            if let Some(model) = &model_ref {
                if existing["data"]["model"] != *model {
                    api.session_switch_model(&id, &body(json!({ "model": model }))?).await.map_err(api_error)?;
                }
            }
            resumed.clone()
        }
        None => {
            let mut create = json!({ "location": { "directory": options.cwd }, "permissions": rules });
            if let Some(model) = &model_ref {
                create["model"] = model.clone();
            }
            if let Some(title) = options.title.as_deref().map(str::trim).filter(|title| !title.is_empty()) {
                create["title"] = Value::from(title);
            }
            let created = tolerant(api.session_create(&body(create)?).await).map_err(|error| api_error(*error))?;
            created["data"]["id"].as_str().ok_or_else(unavailable)?.to_owned()
        }
    };
    // Avant tout message : une commande lancée sans lui aurait l’environnement du serveur.
    give_environment(server, &id, environment).await?;
    // Les consignes partent une seule fois, à la création de la session ; ensuite, un message n’envoie que lui-même.
    // OpenCode garde ses entrées à la reprise, et en redonnerait une entière au modèle dès qu’un mot y change. Un skill
    // activé ou une consigne modifiée entre-temps vaut donc pour la conversation suivante, comme avec Codex.
    if options.resume_session_id.is_some() {
        for child in descendants(server, &id).await {
            let _ = give_environment(server, &child, environment).await;
        }
        return Ok(id);
    }
    for (key, value) in [(INSTRUCTIONS_KEY, &options.instructions), (HISTORY_KEY, &options.history)] {
        let Some(value) = value else { continue };
        let session: types::SessionId = typed(&id)?;
        api.experimental_session_instructions_entry_put(&session, &typed(key)?, &body(json!({ "value": value }))?)
            .await
            .map_err(api_error)?;
    }
    Ok(id)
}

/// Suit `/api/event` du serveur de la session ; rend la main une fois le premier abonnement établi.
async fn watch_events(session: Weak<OpenCode>, on_exit: impl FnOnce() + Send + 'static) -> AppResult<()> {
    let first = {
        let session = session.upgrade().ok_or_else(unavailable)?;
        session.server.stream.event_subscribe().await.map_err(|_| unavailable())?
    };
    app_runtime::spawn(async move {
        let mut response = Some(first);
        let mut reconnected = false;
        loop {
            if let Some(stream) = response.take() {
                if reconnected {
                    if let Some(session) = session.upgrade() {
                        app_runtime::spawn(resync(session));
                    }
                }
                let mut stream = stream.into_inner().into_inner();
                let mut decoder = SseDecoder::default();
                while let Some(Ok(chunk)) = stream.next().await {
                    let Some(live) = session.upgrade() else { return };
                    for payload in decoder.push(&chunk) {
                        // Fermée : ses derniers événements n’intéressent plus personne.
                        if live.stopped.load(Ordering::SeqCst) {
                            continue;
                        }
                        if let Some(event) = ServerEvent::parse(&payload) {
                            if event.session_id.as_deref() == Some(live.id.as_str()) {
                                live.handle_event(&event);
                            } else {
                                live.handle_side_event(&event);
                            }
                        }
                    }
                }
            }
            let Some(live) = session.upgrade() else { return };
            if live.stopped.load(Ordering::SeqCst) {
                on_exit();
                return;
            }
            if live.server.exited() {
                live.stopped.store(true, Ordering::SeqCst);
                live.running.send_replace(false);
                live.sink.exited();
                let stopped = live.state.lock().map(|mut state| state.tasks.stop_all()).unwrap_or_default();
                for event in stopped {
                    live.emit(event);
                }
                live.emit(HarnessEvent::error("OpenCode s’est arrêté. Envoyer un message relance la conversation."));
                live.emit(HarnessEvent::status(SessionStatus::Closed));
                on_exit();
                return;
            }
            drop(live);
            tokio::time::sleep(Duration::from_millis(500)).await;
            reconnected = true;
            let Some(live) = session.upgrade() else { return };
            response = live.server.stream.event_subscribe().await.ok();
        }
    });
    Ok(())
}

/// Rattrapage après une coupure : relit les derniers messages depuis la demande en cours, réémet leur état (mêmes
/// éléments que le direct) et la fin d’exécution manquée, puis les autorisations encore en attente.
async fn resync(session: Arc<OpenCode>) {
    if !*session.running.borrow() {
        return;
    }
    let user_message = {
        let Ok(mut state) = session.state.lock() else { return };
        state.missed = state.user_message_id.is_none();
        state.user_message_id.clone()
    };
    let Some(user_message) = user_message else { return };
    let Ok(id) = session.opencode_id() else { return };
    let api = &session.server.api;
    let page = api.session_message_list(&id, None, Some("50"), Some(types::SessionMessageListOrder::Desc), None).await;
    let Ok(page) = tolerant(page) else { return };
    let mut messages: Vec<Value> = page["data"].as_array().cloned().unwrap_or_default();
    messages.reverse();
    let Some(start) = messages.iter().position(|message| message["id"] == user_message.as_str()) else { return };
    let mut end = None;
    for message in &messages[start..] {
        if message["type"] == "user" {
            // Un message relu est dans l’historique : reçu et pris par le modèle, même si le direct l’a manqué.
            if let Some(client) = mapping::client_id(message) {
                session.emit(HarnessEvent::delivery(client, DeliveryState::Received));
                session.emit(HarnessEvent::delivery(client, DeliveryState::Processing));
            }
        } else if message["type"] == "assistant" {
            for event in mapping::assistant_events(message) {
                session.emit(event);
            }
        } else if let Some(found) = ExecutionEnd::from_idle(message) {
            end = Some(found);
        }
    }
    if let Some(end) = end {
        // Une autre demande a pu partir pendant la lecture : cette fin n’est pas la sienne.
        if session.state.lock().is_ok_and(|state| state.user_message_id.as_deref() == Some(&user_message)) {
            session.finish(end);
        }
        return;
    }
    if let Ok(pending) = tolerant(api.session_permission_list(&id).await) {
        for request in pending["data"].as_array().into_iter().flatten() {
            session.on_permission(request);
        }
    }
}

/// Attente des fournisseurs chargés par les plugins d’OpenCode, juste après le démarrage du serveur.
const PLUGINS_WAIT: Duration = Duration::from_secs(10);
const PLUGINS_POLL: Duration = Duration::from_millis(500);
/// Un modèle cherché arrive en 0,1 à 0,6 s : l’ouverture de la conversation l’attend de près au début.
const MODEL_POLL: Duration = Duration::from_millis(50);
const MODEL_POLL_FOR: Duration = Duration::from_secs(2);

/// `/api/model` lu en JSON brut : la forme d’un modèle évolue à chaque version d’OpenCode (`type`, `compatibility`,
/// `cost` en liste…), et le type généré depuis l’OpenAPI vendu refusait toute la réponse ; la liste restait vide.
/// Seuls l’identifiant, le fournisseur, le nom, l’état et les variantes sont lus.
async fn read_models(server: &Server, cwd: &str) -> AppResult<Vec<Value>> {
    read_list(server, "model", cwd).await
}

/// Liste `/api/<what>` d’un dossier, en JSON brut.
async fn read_list(server: &Server, what: &str, cwd: &str) -> AppResult<Vec<Value>> {
    use generated::ClientInfo as _;
    let api = &server.api;
    let response = api
        .client()
        .get(format!("{}/api/{what}", api.baseurl()))
        .header("api-version", generated::Client::api_version())
        .header("accept", "application/json")
        .query(&[("location[directory]", cwd)])
        .send()
        .await
        .map_err(|_| unavailable())?;
    match response.status().as_u16() {
        200 => {}
        400 | 422 => return Err(AppError::new("OpenCode a refusé la demande d’Alfred.")),
        _ => return Err(unavailable()),
    }
    // Les modèles portent les réglages du fournisseur (clés d’API comprises) : ils ne sortent pas de ce module.
    let body: Value = response.json().await.map_err(|_| unavailable())?;
    Ok(body["data"].as_array().cloned().unwrap_or_default())
}

/// Modèles d’un serveur qui vient de démarrer. Depuis OpenCode 2.4, les plugins se chargent en arrière-plan : juste
/// après le démarrage, la liste est vide ou partielle. On la relit jusqu’à trouver `wanted` (fournisseur, modèle), ou,
/// sans modèle cherché, jusqu’à ce qu’elle ne change plus d’une lecture à l’autre ; au bout de `PLUGINS_WAIT`, on garde
/// la dernière lecture. Le délai part de la première lecture de ce dossier par le serveur : un serveur qui tourne déjà
/// répond tout de suite, même pour un modèle qui n’existe plus.
async fn models_on(server: &Server, cwd: &str, wanted: Option<(&str, &str)>) -> AppResult<Vec<Value>> {
    let opened = server.opened_at(cwd);
    let mut models = read_models(server, cwd).await?;
    loop {
        let found = |models: &[Value]| {
            wanted.is_some_and(|(provider, id)| {
                models.iter().any(|candidate| candidate["providerID"] == provider && candidate["id"] == id)
            })
        };
        if found(&models) || opened.elapsed() >= PLUGINS_WAIT {
            return Ok(models);
        }
        tokio::time::sleep(if wanted.is_some() && opened.elapsed() < MODEL_POLL_FOR { MODEL_POLL } else { PLUGINS_POLL }).await;
        let next = read_models(server, cwd).await?;
        if wanted.is_none() && !next.is_empty() && next.len() == models.len() {
            return Ok(next);
        }
        models = next;
    }
}

/// Serveurs MCP d’OpenCode dans ce dossier. Il les charge après son démarrage : une liste vide se relit jusqu’à
/// `PLUGINS_WAIT`.
pub async fn servers(program: &Path, cwd: &str) -> AppResult<Vec<String>> {
    let server = Server::start(program, cwd, Vec::new(), None).await?;
    let started = std::time::Instant::now();
    let listed = loop {
        match read_list(&server, "mcp", cwd).await {
            Ok(listed) if listed.is_empty() && started.elapsed() < PLUGINS_WAIT => tokio::time::sleep(PLUGINS_POLL).await,
            listed => break listed,
        }
    };
    server.stop();
    let given = listed?.into_iter().filter(|server| server["status"]["status"] != "disabled");
    Ok(given.filter_map(|server| server["name"].as_str().map(str::to_owned)).collect())
}

/// Catalogue des modèles, lu sur un serveur de service sans outils.
pub async fn models(program: &Path, cwd: &str) -> AppResult<Vec<Model>> {
    let server = Server::start(program, cwd, Vec::new(), None).await?;
    let models = models_on(&server, cwd, None).await;
    server.stop();
    Ok(models?
        .iter()
        .filter(|model| model["enabled"] != false && model["status"] != "deprecated")
        .filter_map(|model| {
            let provider = model["providerID"].as_str()?;
            let id = model["id"].as_str()?;
            Some(Model {
                id: format!("{provider}/{id}"),
                name: model["name"].as_str().unwrap_or(id).to_owned(),
                efforts: model["variants"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|variant| variant["id"].as_str().map(str::to_owned))
                    .collect(),
                ..Model::default()
            })
        })
        .collect())
}

// Ce que la session demande à ce harnais. `OpenCode::send` et non `self.send` : sur un `Arc`, la méthode du trait
// passerait avant celle du harnais.
impl super::session::Driver for OpenCode {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folders_of_a_page_are_read_and_written_without_a_prompt() {
        let rules = enclosure::folder_rules(&folders(&["/Users/a/Rapports/".into()], true), Path::new("/espace"));
        assert!(rules.contains(&json!({ "action": "external_directory", "resource": "/Users/a/Rapports/*", "effect": "allow" })));
        assert!(rules.contains(&json!({ "action": "edit", "resource": "/Users/a/Rapports/*", "effect": "allow" })));
    }

    /// Conversation de page : tous les skills d’OpenCode sont refusés ; une autre conversation garde les siens.
    #[test]
    fn a_page_conversation_denies_every_opencode_skill() {
        let page = StartOptions { given_skills_only: true, ..StartOptions::default() };
        assert_eq!(skill_rules_of(&page), vec![json!({ "action": "skill", "resource": "*", "effect": "deny" })]);
        assert!(skill_rules_of(&StartOptions { hands_off: true, ..StartOptions::default() }).is_empty());
        let agent = StartOptions { given_skills_only: true, given_skills: vec!["/espace/skills/meteo".into()], ..StartOptions::default() };
        assert_eq!(skill_rules_of(&agent)[1], json!({ "action": "skill", "resource": "meteo", "effect": "allow" }));
    }

    /// Réponses d’un faux serveur à `session.get`, lues par le vrai client généré.
    async fn session_get(status: u16, payload: Value) -> AppResult<Value> {
        let app = axum::Router::new().fallback(move || async move {
            (axum::http::StatusCode::from_u16(status).unwrap(), axum::Json(payload))
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await });
        let client = reqwest013::Client::builder().no_proxy().build().unwrap();
        let id: types::SessionId = typed("ses_1").unwrap();
        let result = generated::Client::new_with_client(&url, client).session_get(&id).await;
        server.abort();
        tolerant(result).map_err(|error| api_error(*error))
    }

    #[tokio::test]
    async fn a_response_with_new_fields_is_read() {
        let session = json!({ "data": {
            "id": "ses_1", "projectID": "p", "cost": 0, "title": "essai",
            "tokens": { "input": 1, "output": 1, "reasoning": 0, "cache": { "read": 0, "write": 0 } },
            "model": { "id": "m", "providerID": "opencode", "variant": "high" },
            "time": { "created": 1, "updated": 2, "busy": 1, "idle": 2 },
            "location": { "directory": "/tmp" },
        } });
        let read = session_get(200, session).await.unwrap();
        assert_eq!(read["data"]["model"], json!({ "id": "m", "providerID": "opencode", "variant": "high" }));
        assert_eq!(read["data"]["time"]["busy"], 1);
        // Une erreur reste une erreur.
        let error = session_get(404, json!({ "_tag": "SessionNotFoundError" })).await.unwrap_err();
        assert_eq!(error.message, "La session OpenCode est introuvable.");
        assert!(session_get(404, json!(["introuvable"])).await.is_err());
        assert!(session_get(500, json!({})).await.is_err());
    }

    #[test]
    fn modes_become_session_rules() {
        assert_eq!(permissions(Autonomy::Auto, false, false), Vec::<Value>::new());
        let commands = crate::agents::test_skills::<dyn crate::skills::api::SkillCommands>();
        let skill = skill_rules(commands.as_ref(), &["/espace/skills/relire/scripts/relire.py".to_string()], Path::new("/espace"));
        assert!(skill.iter().all(|rule| rule["action"] == "shell" && rule["effect"] == "allow"));
        assert!(skill.iter().any(|rule| rule["resource"] == "python3 skills/relire/scripts/relire.py *"), "{skill:?}");
        assert!(skill_rules(commands.as_ref(), &[], Path::new("/espace")).is_empty());
        assert_eq!(permissions(Autonomy::Workspace, false, true)[0], rule("external_directory", "deny"));
        assert!(permissions(Autonomy::Workspace, false, true).iter().any(|rule| rule["resource"] == "alfred *" && rule["effect"] == "allow"));
        assert_eq!(permissions(Autonomy::Ask, false, false), vec![rule("external_directory", "ask")]);
        assert_eq!(permissions(Autonomy::Strict, false, false).len(), 4);
        assert!(permissions(Autonomy::Auto, true, false).iter().all(|rule| rule["effect"] == "deny"));
        assert_eq!(asked_paths(&json!({ "resources": ["/a/b/*", "c/.env"] }), "/x"), Some(vec!["/a/b".into(), "/x/c/.env".into()]));
        assert_eq!(asked_paths(&json!({ "resources": ["*"] }), "/x"), None, "commande illisible : le chemin est inconnu");
        assert_eq!(asked_paths(&json!({}), "/x"), None);
        assert_eq!(exchange_rule("/data/echanges/c1/")["resource"], "/data/echanges/c1/*");
        assert_eq!(settings_error("x").detail, Some(json!({ "kind": "settings" })));
    }
}
