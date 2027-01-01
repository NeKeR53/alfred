//! Les demandes d’accord de Codex : laisser passer, refuser, ou montrer la carte.

use std::sync::Arc;

use serde_json::{json, Value};

use super::conversation::Inner;
use super::generated as g;
use super::protocol::read;
use super::rpc::Rpc;
use super::translation::{mcp_approval, status_text};
use crate::agents::event::{Activity, ActivityKind, ActivityStatus, ApprovalOption, ApprovalRequest, HarnessEvent, OptionKind};
use crate::agents::session::Autonomy;

impl Inner {
    /// Réponse du cœur à une demande d’accord dans un passage d’automatisation ; `None` : quelqu’un peut répondre.
    fn unattended(&self, method: &str, params: &Value) -> Option<Result<(), String>> {
        use crate::agents::unattended::{answer, Limits, Request};
        if self.options.one_shot {
            return None;
        }
        let paths: Vec<String>;
        let cwd = params["cwd"].as_str().unwrap_or(&self.options.cwd).to_owned();
        let request = if method == "item/commandExecution/requestApproval" {
            Request::Command { command: params["command"].as_str().unwrap_or_default(), cwd: std::path::Path::new(&cwd) }
        } else {
            paths = params["itemId"].as_str().and_then(|item| self.state.lock().ok()?.file_changes.get(item).cloned()).unwrap_or_default();
            Request::Write(&paths)
        };
        answer(self.sink.state(), self.options.conversation.as_deref(), self.options.autonomy, &Limits::of(&self.options), request)
    }

    /// Requête du CLI vers Alfred : une demande d’accord devient une carte, ou une décision selon le mode ; le reste
    /// n’est pas pris en charge.
    pub(super) fn server_request(&self, rpc: &Arc<Rpc>, method: &str, message: &Value) {
        let id = message["id"].clone();
        let params = &message["params"];
        // La CLI `alfred` sort du bac à sable, qui coupe le réseau local : le cœur vérifie lui-même chaque commande.
        if method == "item/commandExecution/requestApproval" && !self.options.one_shot {
            let request = read::<g::CommandExecutionRequestApprovalParams>(params);
            // Le script d’un skill se nomme aussi depuis son dossier : celui de la commande compte, pas celui de l’agent.
            let cwd = request.as_ref().and_then(|request| request.cwd.as_ref()).map(status_text).filter(|cwd| !cwd.is_empty());
            let cwd = cwd.unwrap_or_else(|| self.options.cwd.clone());
            let command = request.and_then(|request| request.command);
            let script = |command: &str| {
                self.sink.state().port::<dyn crate::skills::api::SkillCommands>().is_granted_command(command, &self.options.granted(), std::path::Path::new(&cwd))
                    || self.sink.state().port::<dyn crate::skills::api::SkillCommands>().is_allowed_command(command, &crate::skills::api::prefix_commands(&self.options.cli_commands))
            };
            // Skill classique (sans module) : ses scripts se lancent comme hors d’Alfred.
            if command.as_deref().is_some_and(|command| crate::agents::harness_commands::is_alfred_command(command, crate::agents::harness_commands::Shell::Posix) || script(command)) {
                let _ = rpc.write(&json!({ "id": id, "result": { "decision": "accept" } }));
                return;
            }
        }
        // Un outil MCP de l’utilisateur demande aussi son accord dès que Codex montre les commandes : en accès complet, il
        // passe comme avant (AP-82).
        if self.watched() {
            if let Some(result) = mcp_approval(method, params) {
                let _ = rpc.write(&json!({ "id": id, "result": result }));
                return;
            }
        }
        let card = match method {
            "item/commandExecution/requestApproval" => read::<g::CommandExecutionRequestApprovalParams>(params).map(|request| {
                let detail = [
                    request.command.clone(),
                    request.cwd.as_ref().map(|cwd| format!("dans {}", status_text(cwd))),
                    request.reason.clone(),
                ];
                ("Exécuter une commande", detail.into_iter().flatten().collect::<Vec<_>>().join("\n"))
            }),
            "item/fileChange/requestApproval" => read::<g::FileChangeRequestApprovalParams>(params).map(|request| {
                ("Modifier des fichiers", request.reason.unwrap_or_default())
            }),
            _ => None,
        };
        let Some((title, detail)) = card else {
            let _ = rpc.write(&json!({ "id": id, "error": { "code": -32601, "message": "Cette interaction n’est pas prise en charge par Alfred." } }));
            // Sans quoi le CLI attend une réponse que personne ne voit venir.
            self.emit(HarnessEvent::error("Le CLI demande une interaction non prise en charge. Reprenez la tâche dans le CLI."));
            return;
        };
        // Fichiers d’un dossier déjà donné, même par un lien ou ajouté depuis l’ouverture : pas de carte.
        let own = crate::agents::own_folders::OwnFolders::of(&self.options);
        if method == "item/fileChange/requestApproval" && !self.options.one_shot && matches!(self.options.autonomy, Autonomy::Ask | Autonomy::Workspace) {
            let changed = params["itemId"].as_str().and_then(|item| self.state.lock().ok()?.file_changes.get(item).cloned()).unwrap_or_default();
            if own.hold(self.sink.state(), &changed, true) {
                let _ = rpc.write(&json!({ "id": id, "result": { "decision": "accept" } }));
                return;
            }
        }
        // Passage d’automatisation : personne ne répond à une carte, le cœur répond (AP-68).
        if let Some(verdict) = self.unattended(method, params) {
            let decision = if verdict.is_ok() { "accept" } else { "decline" };
            let _ = rpc.write(&json!({ "id": id, "result": { "decision": decision } }));
            if let Err(reason) = verdict {
                // Codex ne transmet pas de raison : elle se lit dans le fil.
                let item = params["itemId"].as_str().unwrap_or("demande");
                self.emit(HarnessEvent::Activity(
                    Activity::new(format!("refus-{item}"), ActivityKind::Command, title, ActivityStatus::Failed)
                        .detail(Some(detail).filter(|detail| !detail.is_empty()))
                        .content(Some(reason)),
                ));
            }
            return;
        }
        let decision = match (self.options.one_shot, self.options.autonomy) {
            _ if self.watched() => Some("accept"),
            (true, _) | (_, Autonomy::Workspace) => Some("decline"),
            (_, Autonomy::Auto) => Some("accept"),
            _ => None,
        };
        if decision != Some("accept") {
            own.log(self.sink.state(), "Codex", if decision.is_some() { "refus" } else { "carte d’accord" }, &format!("{title} : {detail}"));
        }
        if let Some(decision) = decision {
            let _ = rpc.write(&json!({ "id": id, "result": { "decision": decision } }));
            return;
        }
        let card_id = format!("codex-{}", id.as_i64().map(|id| id.to_string()).unwrap_or_else(|| id.as_str().unwrap_or("?").to_owned()));
        if let Ok(mut state) = self.state.lock() {
            state.approvals.insert(card_id.clone(), id);
        }
        self.emit(HarnessEvent::Approval {
            request: ApprovalRequest {
                id: card_id,
                title: title.into(),
                detail: Some(detail).filter(|detail| !detail.is_empty()),
                options: vec![
                    ApprovalOption::new("accept", "Autoriser", OptionKind::Allow),
                    ApprovalOption::new("acceptForSession", "Autoriser pour cette conversation", OptionKind::AllowAlways),
                    ApprovalOption::new("decline", "Refuser", OptionKind::Deny),
                ],
                in_pill: false,
            },
        });
    }
}
