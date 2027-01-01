//! Les demandes d’accord d’OpenCode : laisser passer, refuser, ou montrer la carte.

use std::path::Path;
use std::sync::Arc;

use serde_json::{json, Value};

use super::conversation::OpenCode;
use super::enclosure;
use super::generated::types;
use super::mapping;
use super::protocol::{api_error, body, typed};
use super::rules::{asked_paths, folders, homes, session_rules};
use crate::agents::adapters::app_runtime;
use crate::agents::agent_skill_fence::AgentFolder;
use crate::agents::event::HarnessEvent;
use crate::agents::session::Autonomy;
use crate::kernel::error::AppResult;

impl OpenCode {
    /// Une demande d’accord. Un dossier de la fiche, le dossier principal et l’espace sont déjà accordés : la demande passe,
    /// quelle que soit la raison d’OpenCode (`.env`, lien, dossier ajouté depuis l’ouverture).
    pub(super) fn on_permission(self: &Arc<Self>, data: &Value) {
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
                app_runtime::spawn(crate::kernel::blocking::off_workers(async move {
                    let _ = session.decide(&asker, &request.id, decision, reason).await;
                }));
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

    pub(super) async fn reply(&self, session: &str, id: &str, decision: &str) -> AppResult<()> {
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
}
