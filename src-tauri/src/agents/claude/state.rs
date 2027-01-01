//! L’état d’une conversation Claude Code : ce qui est ouvert, attendu et suivi.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::agents::event::{Activity, AgentTask, TaskKind};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Block {
    Text,
    Thinking,
    Other,
}

pub(super) struct Pending {
    pub(super) request_id: String,
    pub(super) input: Value,
    pub(super) suggestions: Option<Value>,
}

#[derive(Default)]
pub(super) struct State {
    pub(super) session_id: Option<String>,
    /// Dernier modèle que le CLI a déclaré avoir lancé.
    pub(super) model: Option<String>,
    pub(super) closed: bool,
    pub(super) responding: bool,
    pub(super) sequence: u64,
    /// Message en cours de diffusion et type de chacun de ses blocs.
    pub(super) stream_message: Option<String>,
    pub(super) streamed: HashSet<String>,
    pub(super) blocks: HashMap<i64, Block>,
    pub(super) activities: HashMap<String, Activity>,
    /// Réflexions ouvertes, terminées à leur `content_block_stop`.
    pub(super) thinking: HashSet<String>,
    pub(super) approvals: HashMap<String, Pending>,
    /// Motif d’un message d’erreur synthétique du CLI (non connecté, quota).
    pub(super) cli_error: Option<String>,
    /// Tâches de l’agent en cours (`task_started`), par identifiant de tâche du CLI.
    pub(super) tasks: HashMap<String, AgentTask>,
    /// Appel d’outil qui a lancé un sous-agent → tâche qui montre son déroulé (la sienne, ou celle du sous-agent qui
    /// l’a lancé).
    pub(super) owners: HashMap<String, String>,
    /// Outils en cours des sous-agents, avec leur tâche.
    pub(super) child_activities: HashMap<String, (String, Activity)>,
    /// Fichiers de sortie des commandes de fond.
    pub(super) outputs: HashMap<String, std::path::PathBuf>,
    /// Requêtes de contrôle d’Alfred (`stop_task`) qui attendent leur réponse.
    pub(super) controls: HashMap<String, tokio::sync::oneshot::Sender<Result<(), String>>>,
}

impl State {
    /// Retient quelle tâche montre le déroulé du sous-agent lancé par un appel d’outil (`task_started`).
    pub(super) fn own(&mut self, message: &Value) {
        let (true, Some(id), Some(tool)) =
            (message["subtype"] == "task_started", message["task_id"].as_str(), message["tool_use_id"].as_str())
        else {
            return;
        };
        if message["task_type"] != "local_agent" {
            return;
        }
        // Lancé par un sous-agent : il se montre dans la tâche de celui-ci.
        let through = self.child_activities.get(tool).map(|(task, _)| task.clone());
        self.owners.insert(tool.to_owned(), through.unwrap_or_else(|| id.to_owned()));
    }

    /// Commande de fond lancée par l’outil `tool` : sa commande et son fichier de sortie, annoncé dans le résultat
    /// (« Output is being written to: … »). Rend la tâche complétée.
    pub(super) fn background_output(&mut self, tool: &str, command: Option<&str>, result: &str) -> Option<AgentTask> {
        let task = self
            .tasks
            .values_mut()
            .find(|task| task.kind == TaskKind::Command && task.item_id.as_deref() == Some(tool))?;
        let path = result.split_once("is being written to: ")?.1;
        let path = &path[..path.find(".output")? + ".output".len()];
        let file = crate::agents::task_output::output_file(&task.task_id, path)?;
        task.output = true;
        task.detail = task.detail.take().or_else(|| command.map(str::to_owned));
        let task = task.clone();
        self.outputs.insert(task.task_id.clone(), file);
        Some(task)
    }
}
