//! Les demandes d’autorisation de Claude Code : laisser passer, refuser, ou montrer la carte.

use std::path::Path;

use serde_json::{json, Value};

use super::arguments::RULE_HOOK;
use super::conversation::Inner;
use super::state::Pending;
use super::translation::{approval_for, text, PLAN_TOOL};
use crate::agents::event::HarnessEvent;
use crate::agents::session::Autonomy;

/// Décision de Rust sur une demande d’autorisation, avant toute carte.
#[derive(Debug, PartialEq)]
pub(super) enum Decision {
    Allow,
    Deny(String),
    Ask,
}

pub(super) fn decide(tool: &str, autonomy: Autonomy, one_shot: bool) -> Decision {
    if tool == PLAN_TOOL && !one_shot {
        // Le plan ne touche à rien : il ne demande jamais d’accord.
        return Decision::Allow;
    }
    if tool == "AskUserQuestion" {
        return Decision::Deny("Pose ta question directement dans ta réponse : l’utilisateur te répondra dans la conversation.".into());
    }
    if one_shot {
        return Decision::Deny("Aucun outil n’est disponible pour cet appel.".into());
    }
    match autonomy {
        Autonomy::Auto => Decision::Allow,
        Autonomy::Workspace => Decision::Deny("Refusé : en mode espace de travail, tu n’agis que dans ton dossier de travail.".into()),
        Autonomy::Ask | Autonomy::Strict => Decision::Ask,
    }
}

impl Inner {
    /// Dans un passage d’automatisation, personne ne répond à une carte : le cœur répond (AP-68).
    fn unattended(&self, tool: &str, input: &Value) -> Decision {
        use crate::agents::unattended::Request;
        let decision = decide(tool, self.autonomy, self.one_shot);
        if self.one_shot || matches!(tool, PLAN_TOOL | "AskUserQuestion") {
            return decision;
        }
        let paths: Vec<String> = ["file_path", "notebook_path", "path"].iter().filter_map(|key| text(&input[*key]).map(str::to_owned)).collect();
        let request = match tool {
            "Bash" | "PowerShell" => Request::Command { command: input["command"].as_str().unwrap_or_default(), cwd: Path::new(&self.cwd) },
            "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => Request::Write(&paths),
            "Read" | "Glob" | "Grep" => Request::Read(&paths),
            tool => Request::Other(tool),
        };
        match crate::agents::unattended::answer(self.sink.state(), self.conversation.as_deref(), self.autonomy, &self.limits, request) {
            Some(Ok(())) => Decision::Allow,
            Some(Err(reason)) => Decision::Deny(reason),
            None => decision,
        }
    }

    /// L’outil reste-t-il dans les dossiers déjà donnés ? Claude Code demande alors pour une commande qu’il ne connaît pas,
    /// un lien, ou un dossier ajouté à la fiche depuis l’ouverture. Une règle de l’utilisateur et les fichiers que Claude
    /// Code protège (`.git`, `.claude`) gardent leur carte.
    fn already_granted(&self, tool: &str, input: &Value, reason: Option<&str>, shell: Option<crate::agents::harness_commands::Shell>) -> bool {
        if self.one_shot || matches!(reason, Some("rule" | "safetyCheck" | "hook")) {
            return false;
        }
        let state = self.sink.state();
        let paths: Vec<String> = ["file_path", "notebook_path", "path"].iter().filter_map(|key| text(&input[*key]).map(str::to_owned)).collect();
        match (tool, self.autonomy) {
            ("Read" | "Glob" | "Grep", Autonomy::Ask | Autonomy::Workspace) => self.own.hold(state, &paths, false),
            ("Edit" | "MultiEdit" | "Write" | "NotebookEdit", Autonomy::Ask | Autonomy::Workspace) => self.own.hold(state, &paths, true),
            // « Seulement dans son dossier » : le bac à sable lance déjà ces commandes sans demande.
            (_, Autonomy::Ask) if shell.is_some() => {
                let windows = matches!(shell, Some(crate::agents::harness_commands::Shell::PowerShell)) || cfg!(windows);
                self.own.keep(state, input["command"].as_str().unwrap_or_default(), windows)
            }
            _ => false,
        }
    }

    pub(super) fn handle_control(&self, request_id: &str, request: &Value) {
        if request["subtype"] == "hook_callback" && request["callback_id"] == RULE_HOOK {
            let rule = crate::agents::agent_outside::RULE;
            let _ = self.respond(request_id, json!({ "hookSpecificOutput": { "hookEventName": "SubagentStart", "additionalContext": rule } }));
            return;
        }
        if request["subtype"] != "can_use_tool" {
            let _ = self.write(&json!({ "type": "control_response", "response": { "subtype": "error", "request_id": request_id, "error": "Requête non prise en charge par Alfred." } }));
            return;
        }
        let tool = request["tool_name"].as_str().unwrap_or("outil");
        let input = request["input"].clone();
        // La CLI `alfred` seule, sans rien d’enchaîné : le cœur vérifie chaque commande, rien à demander. Le script d’un
        // skill permis passe aussi, de toutes les façons de l’écrire, que les règles du lancement ne citent pas (AP-59).
        let shell = match tool {
            "Bash" => Some(crate::agents::harness_commands::Shell::Posix),
            // Windows sans Git Bash : Claude Code passe par PowerShell.
            "PowerShell" => Some(crate::agents::harness_commands::Shell::PowerShell),
            _ => None,
        };
        let known = !self.one_shot
            && shell.zip(input["command"].as_str()).is_some_and(|(shell, command)| {
                crate::agents::harness_commands::is_alfred_command(command, shell)
                    || crate::agents::harness_commands::is_granted_command(command, shell, &self.granted, Path::new(&self.cwd))
            });
        let known = known || self.already_granted(tool, &input, request["decision_reason_type"].as_str(), shell);
        let decision = if known { Decision::Allow } else { self.unattended(tool, &input) };
        let what = || format!("{tool} {input} ({})", request["decision_reason"].as_str().unwrap_or("sans raison"));
        match decision {
            Decision::Allow => {
                let _ = self.respond(request_id, json!({ "behavior": "allow", "updatedInput": input }));
            }
            Decision::Deny(message) => {
                self.own.log(self.sink.state(), "Claude Code", "refus", &what());
                let _ = self.respond(request_id, json!({ "behavior": "deny", "message": message }));
            }
            Decision::Ask => {
                self.own.log(self.sink.state(), "Claude Code", "carte d’accord", &what());
                let id = format!("claude-{request_id}");
                let suggestions = request["permission_suggestions"]
                    .as_array()
                    .filter(|suggestions| !suggestions.is_empty())
                    .map(|suggestions| Value::Array(suggestions.clone()));
                let card = approval_for(&id, tool, &input, suggestions.is_some());
                if let Ok(mut state) = self.state.lock() {
                    state.approvals.insert(id, Pending { request_id: request_id.to_owned(), input, suggestions });
                }
                self.emit(HarnessEvent::Approval { request: card });
            }
        }
    }
}
