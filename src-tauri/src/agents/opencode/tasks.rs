//! Tâches d’OpenCode 2.4 : sous-agents (sessions filles, `session.created` avec `parentID`) et commandes de fond
//! (`experimental.job.updated`). Le déroulé d’une session fille va dans sa tâche, jamais dans le fil. Format relevé
//! le 2026-12-03 avec `opencode` 2.4.3 (`tests_reel::opencode_deroule_des_taches`).

use std::collections::HashMap;
use std::path::PathBuf;

use serde_json::Value;

use super::mapping::{ExecutionEnd, LiveMapper, ServerEvent};
use crate::agents::event::{ActivityKind, AgentTask, HarnessEvent, TaskKind, TaskStatus};
use crate::agents::task_output::output_file;

#[derive(Default)]
pub(super) struct Tasks {
    tasks: HashMap<String, AgentTask>,
    /// Session fille → tâche qui la montre : elle-même, ou le sous-agent qui l’a lancée.
    sessions: HashMap<String, String>,
    mappers: HashMap<String, LiveMapper>,
    outputs: HashMap<String, PathBuf>,
}

fn job_status(status: &str) -> TaskStatus {
    match status {
        "running" | "pending" => TaskStatus::Running,
        "completed" | "succeeded" => TaskStatus::Completed,
        "failed" | "error" => TaskStatus::Failed,
        _ => TaskStatus::Stopped,
    }
}

impl Tasks {
    /// Vrai si la session est celle d’un sous-agent de la conversation.
    pub fn owns(&self, session: &str) -> bool {
        self.sessions.contains_key(session)
    }

    pub fn output(&self, task: &str) -> Option<PathBuf> {
        self.outputs.get(task).cloned()
    }

    /// Vrai si la tâche est un sous-agent en cours : sa session s’interrompt seule.
    pub fn stoppable(&self, task: &str) -> bool {
        self.tasks.get(task).is_some_and(|task| task.stoppable && !task.status.finished())
    }

    /// Sessions des sous-agents encore au travail, avec celles qu’ils ont lancées.
    pub fn running_sessions(&self) -> Vec<String> {
        self.sessions
            .iter()
            .filter(|(_, root)| self.tasks.get(*root).is_some_and(|task| !task.status.finished()))
            .map(|(session, _)| session.clone())
            .collect()
    }

    /// Tâches qui tournaient, arrêtées avec le serveur.
    pub fn stop_all(&mut self) -> Vec<HarnessEvent> {
        self.tasks
            .values_mut()
            .filter(|task| !task.status.finished())
            .map(|task| {
                task.finish(TaskStatus::Stopped, None);
                HarnessEvent::Task(task.clone())
            })
            .collect()
    }

    /// Événements de tâche tirés d’un événement du serveur ; `main` est la session de la conversation.
    pub fn map(&mut self, main: &str, event: &ServerEvent) -> Vec<HarnessEvent> {
        let data = &event.data;
        match event.kind.as_str() {
            "session.created" => self.created(main, data),
            "shell.created" => {
                let info = &data["info"];
                if let (Some(id), Some(file)) = (info["id"].as_str(), info["file"].as_str()) {
                    if let Some(path) = output_file(id, file) {
                        self.outputs.insert(id.to_owned(), path);
                    }
                }
                Vec::new()
            }
            "experimental.job.updated" => self.job(main, &data["info"]),
            _ => match event.session_id.as_deref() {
                Some(session) if self.owns(session) => self.child(session, event),
                _ => Vec::new(),
            },
        }
    }

    fn created(&mut self, main: &str, data: &Value) -> Vec<HarnessEvent> {
        let (Some(id), Some(parent)) = (data["sessionID"].as_str(), data["parentID"].as_str()) else { return Vec::new() };
        if let Some(root) = self.sessions.get(parent).cloned() {
            self.sessions.insert(id.to_owned(), root);
            return Vec::new();
        }
        if parent != main || self.tasks.contains_key(id) {
            return Vec::new();
        }
        self.sessions.insert(id.to_owned(), id.to_owned());
        let mut task = AgentTask::new(id, TaskKind::Agent, data["title"].as_str().unwrap_or_default());
        task.stoppable = true;
        self.tasks.insert(id.to_owned(), task.clone());
        vec![HarnessEvent::Task(task)]
    }

    fn job(&mut self, main: &str, info: &Value) -> Vec<HarnessEvent> {
        let Some(id) = info["id"].as_str() else { return Vec::new() };
        if info["sessionID"] != main {
            return Vec::new();
        }
        let agent = info["kind"] == "subagent";
        if agent {
            self.sessions.entry(id.to_owned()).or_insert_with(|| id.to_owned());
        }
        let before = self.tasks.get(id).cloned();
        let task = self.tasks.entry(id.to_owned()).or_insert_with(|| {
            let kind = if agent { TaskKind::Agent } else { TaskKind::Command };
            let mut task = AgentTask::new(id, kind, info["title"].as_str().unwrap_or_default());
            task.stoppable = agent;
            task
        });
        task.background = true;
        if let Some(started) = info["time"]["started"].as_u64() {
            task.started_at = started;
        }
        if !agent {
            task.detail = info["command"].as_str().map(str::to_owned);
            task.output = self.outputs.contains_key(id);
        }
        let status = job_status(info["status"].as_str().unwrap_or("running"));
        if status.finished() && !task.status.finished() {
            task.finish(status, info["time"]["completed"].as_u64());
        } else if !status.finished() {
            task.restart();
        }
        let task = task.clone();
        if before.as_ref() == Some(&task) {
            return Vec::new();
        }
        vec![HarnessEvent::Task(task)]
    }

    fn child(&mut self, session: &str, event: &ServerEvent) -> Vec<HarnessEvent> {
        let Some(root) = self.sessions.get(session).cloned() else { return Vec::new() };
        if session == root {
            if let Some(task) = self.tasks.get_mut(&root) {
                let before = task.clone();
                match event.kind.as_str() {
                    "session.inbox.enqueued" if task.detail.is_none() => {
                        task.detail = event.data["item"]["payload"]["text"].as_str().map(mission);
                    }
                    "session.execution.started" => task.restart(),
                    kind => match ExecutionEnd::from_event(kind, &event.data) {
                        Some(_) if task.status.finished() => {}
                        Some(ExecutionEnd::Succeeded) => task.finish(TaskStatus::Completed, None),
                        Some(ExecutionEnd::Interrupted) => task.finish(TaskStatus::Stopped, None),
                        Some(ExecutionEnd::Failed(message)) => {
                            task.result = Some(message);
                            task.finish(TaskStatus::Failed, None);
                        }
                        None => {}
                    },
                }
                if *task != before {
                    return vec![HarnessEvent::Task(task.clone())];
                }
            }
        }
        let mapped = self.mappers.entry(session.to_owned()).or_default().map(event);
        let mut out = Vec::new();
        for mapped in mapped {
            match mapped {
                HarnessEvent::Activity(activity) if activity.kind != ActivityKind::Analysis => {
                    out.push(HarnessEvent::TaskActivity { task_id: root.clone(), activity });
                }
                // Texte du sous-agent, au fil de l’eau ; complet, c’est aussi son compte rendu. Celui d’un sous-agent de ce
                // sous-agent reste à lui.
                HarnessEvent::Message { item_id, content, replace } if session == root && !content.is_empty() => {
                    let complete = replace == Some(true);
                    let report = (complete && !content.trim().is_empty()).then(|| content.clone());
                    out.push(HarnessEvent::task_text(root.clone(), item_id, content, complete));
                    if let (Some(report), Some(task)) = (report, self.tasks.get_mut(&root)) {
                        task.result = Some(report);
                        out.push(HarnessEvent::Task(task.clone()));
                    }
                }
                _ => {}
            }
        }
        out
    }
}

/// Mission donnée au sous-agent, sans la phrase qu’OpenCode met devant.
fn mission(text: &str) -> String {
    text.strip_prefix("You are a subagent spawned by another session.").unwrap_or(text).trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn event(kind: &str, data: Value) -> ServerEvent {
        ServerEvent::parse(&json!({ "type": kind, "data": data }).to_string()).unwrap()
    }

    fn task(events: &[HarnessEvent]) -> AgentTask {
        match events {
            [HarnessEvent::Task(task)] => task.clone(),
            other => panic!("une tâche attendue : {other:?}"),
        }
    }

    #[test]
    fn a_subagent_keeps_its_course_and_its_report() {
        let mut tasks = Tasks::default();
        assert!(tasks.map("main", &event("session.created", json!({ "sessionID": "autre", "parentID": "ailleurs" }))).is_empty());
        let started = task(&tasks.map("main", &event("session.created", json!({ "sessionID": "c1", "parentID": "main", "title": "Relire" }))));
        assert_eq!((started.kind, started.title.as_str(), started.background, started.stoppable), (TaskKind::Agent, "Relire", false, true));
        let job = json!({ "kind": "subagent", "id": "c1", "sessionID": "main", "status": "running", "title": "Relire", "time": { "started": 5 } });
        assert!(task(&tasks.map("main", &event("experimental.job.updated", json!({ "info": job })))).background);
        let asked = json!({ "sessionID": "c1", "inboxID": "i", "item": { "payload": { "text": "You are a subagent spawned by another session.\nLis a.txt" } } });
        assert_eq!(task(&tasks.map("main", &event("session.inbox.enqueued", asked))).detail.as_deref(), Some("Lis a.txt"));
        let called = tasks.map("main", &event("session.tool.input.started", json!({ "sessionID": "c1", "id": "t1", "name": "read" })));
        assert!(called.iter().all(|event| matches!(event, HarnessEvent::TaskActivity { task_id, .. } if task_id == "c1")));
        // Une session lancée par le sous-agent se montre dans sa tâche.
        assert!(tasks.map("main", &event("session.created", json!({ "sessionID": "c2", "parentID": "c1" }))).is_empty());
        assert!(tasks.owns("c2"));
        let text = json!({ "sessionID": "c1", "assistantMessageID": "m", "ordinal": 0, "text": "bonjour" });
        let written = tasks.map("main", &event("session.text.ended", text));
        assert!(matches!(&written[..], [HarnessEvent::TaskText { task_id, content, replace: Some(true), .. }, HarnessEvent::Task(task)]
            if task_id == "c1" && content == "bonjour" && task.result.as_deref() == Some("bonjour")), "{written:?}");
        assert!(tasks.stoppable("c1"));
        assert!(tasks.map("main", &event("session.execution.succeeded", json!({ "sessionID": "c2" }))).is_empty());
        assert_eq!(task(&tasks.map("main", &event("session.execution.succeeded", json!({ "sessionID": "c1" })))).status, TaskStatus::Completed);
        assert!(!tasks.stoppable("c1") && tasks.stop_all().is_empty());
        // Relancé, il tourne à nouveau ; le serveur arrêté l’arrête.
        assert_eq!(task(&tasks.map("main", &event("session.execution.started", json!({ "sessionID": "c1" })))).status, TaskStatus::Running);
        assert_eq!(task(&tasks.stop_all()).status, TaskStatus::Stopped);
    }

    #[test]
    fn a_background_command_gives_its_output_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sh_1.out");
        let mut tasks = Tasks::default();
        tasks.map("main", &event("shell.created", json!({ "info": { "id": "sh_1", "file": file } })));
        let job = |session: &str, status: &str| {
            event("experimental.job.updated", json!({ "info": { "kind": "shell", "id": "sh_1", "sessionID": session,
                "status": status, "title": "npm run dev", "command": "npm run dev", "time": { "started": 5, "completed": 9 } } }))
        };
        assert!(tasks.map("main", &job("autre", "running")).is_empty());
        let started = task(&tasks.map("main", &job("main", "running")));
        assert_eq!((started.kind, started.background, started.stoppable, started.output), (TaskKind::Command, true, false, true));
        assert_eq!(tasks.output("sh_1"), Some(file));
        assert!(tasks.map("main", &job("main", "running")).is_empty());
        let done = task(&tasks.map("main", &job("main", "completed")));
        assert_eq!((done.status, done.ended_at), (TaskStatus::Completed, Some(9)));
    }
}
