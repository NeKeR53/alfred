//! L’état d’une conversation Codex : son fil, son tour, ses accords et son travail de fond.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::agents::event::AgentTask;

#[derive(Default)]
pub(super) struct State {
    pub(super) thread_id: Option<String>,
    pub(super) turn_id: Option<String>,
    /// Tours interrompus par Alfred : leur fin, confirmée plus tard par le CLI, ne concerne plus le tour suivant.
    pub(super) interrupted: HashSet<String>,
    /// Demandes d’accord en attente : identifiant affiché → identifiant de la requête du CLI.
    pub(super) approvals: HashMap<String, Value>,
    pub(super) last_error: Option<String>,
    pub(super) closed: bool,
    /// Commandes et sous-agents en cours (`track_tasks`).
    pub(super) tasks: HashMap<String, AgentTask>,
    /// Commandes qui ont leur propre processus (`unifiedExecStartup`) : elles survivent à la fin de leur tour (AP-151,
    /// vérifié avec `codex app-server` 0.179.0).
    pub(super) living: HashSet<String>,
    /// Tour en cours de chaque sous-agent, pour l’interrompre seul.
    pub(super) child_turns: HashMap<String, String>,
    /// Commandes lancées pendant le tour en cours, sous-agents compris : l’arrêt les coupe. Un serveur laissé par un tour
    /// d’avant continue.
    pub(super) turn_commands: HashSet<String>,
    /// Fichiers de chaque modification en cours, par élément du fil.
    pub(super) file_changes: HashMap<String, Vec<String>>,
    /// Jetons du tour en cours (AP-17) : somme des `last` de `thread/tokenUsage/updated`, un par appel du modèle.
    pub(super) usage: Option<(u64, u64)>,
    /// Sous-agents et commandes de fond finis dont la conversation n’a pas reçu le résultat (AP-87, AP-138, AP-151).
    pub(super) unreported: Vec<AgentTask>,
    /// Sous-agents dont rien ne sera rendu : lus par un `wait_agent`, ou coupés par « Arrêter ».
    pub(super) settled: HashSet<String>,
    /// Alfred relance la conversation avec ces résultats : un tour part.
    pub(super) waking: bool,
    /// Un message part : son tour n’est pas encore ouvert.
    pub(super) sending: bool,
    /// Dernier tour ouvert par le réveil : un message parti au même instant s’y glisse.
    pub(super) woken: Option<String>,
    /// Une réponse vient de finir : le réveil attend `WAKE_GRACE`. `rest` compte ces fins.
    pub(super) settling: bool,
    pub(super) rest: u64,
}
