//! Où partent les événements d’une session, et ce qu’ils disent au passage : travaux de fond, sous-agents, éveil du poste.

use std::sync::{Arc, Mutex};

use serde_json::Value;

use super::super::event::{HarnessEvent, SessionStatus};
use super::super::Output;
use crate::kernel::state::AppState;

/// Destination des événements d’une session, avec sa poignée.
#[derive(Clone)]
pub struct Sink {
    pub(super) state: Arc<AppState>,
    pub(super) output: Output,
    /// Réveillé à chaque retour au repos du harnais : `agents.cancel` s’en sert de confirmation.
    pub(super) rest: Arc<tokio::sync::Notify>,
    pub(super) handle: String,
    /// Conversation de la session : les travaux de ses sous-agents sont gardés avec elle (AP-142). `None` pour un appel
    /// unique.
    pub(super) conversation: Option<String>,
    /// Appels à `alfred plan`, dont seul le plan se montre.
    pub(super) plan_calls: Arc<Mutex<PlanCalls>>,
    /// Ce que le cœur sait des commandes de skill de la session.
    pub(super) watch: Option<Arc<crate::agents::agent_outside::Watch>>,
    /// Sous-agents natifs au travail : les workers de la conversation (AP-87).
    pub(super) workers: Arc<Mutex<std::collections::HashSet<String>>>,
    /// Le tour en cours tient Alfred éveillé (AP-148), jusqu’au repos du harnais ou à la fin de sa session.
    pub(super) busy: Arc<Mutex<Option<crate::kernel::busy::Busy>>>,
    /// Commandes de fond de la conversation, pour relancer l’agent si elles meurent avec la session (AP-151).
    pub(super) follow: Option<Arc<super::super::watches::Follow>>,
}

impl Sink {
    /// Le cœur lit-il chaque commande de cette session, même là où le harnais ne demande rien ?
    pub fn watched(&self) -> bool {
        self.watch.is_some()
    }

    pub fn state(&self) -> &AppState {
        &self.state
    }

    /// Le harnais s’est arrêté de lui-même : ses commandes de fond sont perdues (AP-151). Appelé avant d’annoncer leur fin.
    pub fn exited(&self) {
        self.end_tasks(super::super::watches::Fate::Lost, "exited");
    }

    pub(super) fn end_tasks(&self, fate: super::super::watches::Fate, cause: &str) {
        if let Some(follow) = &self.follow {
            follow.end(&self.state, fate, cause);
        }
    }

    pub fn emit(&self, event: HarnessEvent) {
        if let HarnessEvent::Task(task) = &event {
            if let Some(follow) = &self.follow {
                follow.task(task);
            }
            if task.kind == super::super::event::TaskKind::Agent {
                if let Ok(mut workers) = self.workers.lock() {
                    if task.status.finished() {
                        workers.remove(&task.task_id);
                    } else {
                        workers.insert(task.task_id.clone());
                    }
                }
            }
        }
        if let HarnessEvent::Activity(activity) = &event {
            if self.plan_calls.lock().is_ok_and(|mut calls| !calls.shows(activity)) {
                return;
            }
        }
        if let HarnessEvent::Status { status } = &event {
            if let Ok(mut busy) = self.busy.lock() {
                match status {
                    SessionStatus::Responding => {
                        busy.get_or_insert_with(crate::kernel::busy::hold);
                    }
                    SessionStatus::Idle | SessionStatus::Closed => *busy = None,
                    _ => {}
                }
            }
        }
        if let Some(conversation) = &self.conversation {
            super::super::task_course::record(&self.state, conversation, &event);
        }
        let Ok(mut payload) = serde_json::to_value(&event) else {
            return;
        };
        if let Some(object) = payload.as_object_mut() {
            object.insert("session".into(), Value::String(self.handle.clone()));
        }
        match &self.output {
            Output::Events => self.state.emit("agent:event", payload),
            Output::Channel(send) => send(payload),
        }
        if matches!(event, HarnessEvent::Status { status: SessionStatus::Idle }) {
            self.rest.notify_waiters();
        }
    }
}

/// Tri des activités d’une session : un appel à `alfred plan` ne se montre pas. Un harnais peut annoncer l’outil avant
/// sa commande (OpenCode : démarrage sans entrée, puis entrée, puis fin) : l’activité déjà montrée reçoit alors une
/// dernière fois l’événement qui révèle la commande, pour que l’interface la retire, puis plus rien.
#[derive(Default)]
pub(super) struct PlanCalls {
    shown: std::collections::HashSet<String>,
    hidden: std::collections::HashSet<String>,
}

impl PlanCalls {
    pub(super) fn shows(&mut self, activity: &super::super::event::Activity) -> bool {
        let id = &activity.item_id;
        if self.hidden.contains(id) {
            return false;
        }
        if is_plan_call(activity) {
            self.hidden.insert(id.clone());
            // Déjà montrée : cet événement passe, l’interface le reconnaît et retire la ligne.
            return self.shown.remove(id);
        }
        self.shown.insert(id.clone());
        true
    }
}

/// Un appel au plan d’Alfred : la commande `alfred plan …` (seule ou dans `sh -lc`, `bash -lc`, `powershell -Command`…),
/// ou l’outil `alfred_plan`. Comme une liste de tâches du harnais, il ne se montre que dans le plan.
pub(super) fn is_plan_call(activity: &super::super::event::Activity) -> bool {
    use super::super::event::ActivityKind;
    match activity.kind {
        ActivityKind::Command => activity.detail.as_deref().is_some_and(is_plan_command),
        ActivityKind::Tool => [Some(activity.title.as_str()), activity.detail.as_deref()]
            .into_iter()
            .flatten()
            .any(|name| matches!(name.trim(), "alfred_plan" | "mcp__alfred__plan" | "alfred.plan")),
        _ => false,
    }
}

/// `alfred plan …` derrière une éventuelle enveloppe de shell, sans autre commande avant.
pub fn is_plan_command(command: &str) -> bool {
    let mut rest = command.trim();
    // Enveloppes : `sh -lc '…'`, `/bin/zsh -lc "…"`, `powershell -NoProfile -Command "…"`, `cmd /c …`.
    loop {
        let unquoted = rest.trim_matches(|c| c == '\'' || c == '"' || c == '&' || c == ' ');
        if let Some(found) = direct_plan(unquoted) {
            return found;
        }
        let Some((program, tail)) = unquoted.split_once(char::is_whitespace) else { return false };
        let name = program.rsplit(['/', '\\']).next().unwrap_or(program).to_ascii_lowercase();
        let name = name.trim_end_matches(".exe").trim_end_matches(".cmd").trim_end_matches(".ps1");
        match name {
            "alfred" => return tail.split_whitespace().next() == Some("plan"),
            "sh" | "bash" | "zsh" | "pwsh" | "powershell" | "cmd" => {
                // Options de l’enveloppe (`-lc`, `-NoProfile`, `-Command`, `/c`) jusqu’à la commande.
                let mut tail = tail.trim_start();
                while let Some(option) = tail.split_whitespace().next().filter(|word| word.starts_with('-') || word.starts_with('/') && word.len() == 2) {
                    tail = tail[option.len()..].trim_start();
                }
                rest = tail;
            }
            _ => return false,
        }
    }
}

/// `…/alfred plan …` lancé par son chemin complet, même avec des espaces (« Application Support ») : `None` si la
/// commande ne commence pas par un chemin.
fn direct_plan(command: &str) -> Option<bool> {
    if !(command.starts_with('/') || command.starts_with('~') || command.get(1..3) == Some(":\\")) {
        return None;
    }
    let lower = command.to_ascii_lowercase();
    let (index, _) = lower.match_indices("alfred").find(|(index, _)| lower[..*index].ends_with(['/', '\\']))?;
    if command[..index].contains([';', '|', '&', '`', '$']) {
        return Some(false);
    }
    let tail = lower[index + "alfred".len()..].trim_start_matches(".exe").trim_start_matches(".cmd");
    Some(tail.starts_with(char::is_whitespace) && tail.split_whitespace().next() == Some("plan"))
}
