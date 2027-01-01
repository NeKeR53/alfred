//! La conversation Codex que se partagent le pilote et la lecture du serveur : son état, ses droits, ses cartes.

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::config::{fence_profile, page_policy, policy};
use super::rpc::Rpc;
use super::state::State;
use crate::agents::event::HarnessEvent;
use crate::agents::session::{Autonomy, Sink, StartOptions};

pub(super) struct Inner {
    pub(super) sink: Sink,
    pub(super) options: StartOptions,
    pub(super) state: Mutex<State>,
    /// Prévient le registre des sessions quand le processus s’arrête de lui-même.
    pub(super) forget: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Inner {
    pub(super) fn emit(&self, event: HarnessEvent) {
        self.sink.emit(event);
    }

    pub(super) fn policy(&self) -> (Value, Value, Value) {
        let (approval, sandbox, turn) = page_policy(&self.options, cfg!(windows))
            .unwrap_or_else(|| policy(self.options.autonomy, &self.options.roots(), self.options.one_shot, cfg!(windows)));
        // Accès complet, donc aucune carte : le cœur accepte tout. `never` refuserait une suppression forcée. `untrusted`
        // montre chaque commande : seulement dans un passage en « Demander », où le cœur tient les dossiers de la fiche
        // (`unattended`). Ailleurs, il bloquait tout sur un poste qui impose le relecteur de Codex.
        let approval = match self.watched() {
            true if self.options.autonomy == Autonomy::Ask && self.is_run() => json!("untrusted"),
            true => json!("on-request"),
            false => approval,
        };
        // Agent à fiche : le profil de permissions du processus (`fence_profile`) fait le bac à sable ; une politique
        // envoyée par le fil ou le tour le remplacerait, refus de lecture compris.
        if fence_profile(&self.options, cfg!(windows)).is_some() {
            return (approval, Value::Null, Value::Null);
        }
        (approval, sandbox, turn)
    }

    fn is_run(&self) -> bool {
        self.options.conversation.as_deref().is_some_and(|conversation| crate::agents::unattended::is_run(self.sink.state(), conversation))
    }

    /// Conversation en accès complet : le cœur répond à toutes les demandes de Codex.
    pub(super) fn watched(&self) -> bool {
        self.sink.watched()
            && policy(self.options.autonomy, &self.options.roots(), self.options.one_shot, cfg!(windows)).1 == "danger-full-access"
    }

    pub(super) fn close_approvals(&self, rpc: &Arc<Rpc>, decision: Option<&str>) {
        let approvals: Vec<(String, Value)> =
            self.state.lock().map(|mut state| state.approvals.drain().collect()).unwrap_or_default();
        for (id, rpc_id) in approvals {
            if let Some(decision) = decision {
                let _ = rpc.write(&json!({ "id": rpc_id, "result": { "decision": decision } }));
            }
            self.emit(HarnessEvent::ApprovalClosed { id });
        }
    }
}
