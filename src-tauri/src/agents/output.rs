//! Où partent les événements d’un agent.

use std::sync::Arc;

use serde_json::Value;

/// Destination des sorties d’un agent. Dans la fenêtre, comme dans OneApp, un `Channel` Tauri propre à la session :
/// rapide et sans perte. Le bus d’événements commun, borné, jette les messages quand la fenêtre prend du retard,
/// ce qui arrive sous Windows avec un CLI bavard comme Codex ; il ne sert plus qu’au pont de développement.
#[derive(Clone)]
pub enum Output {
    Events,
    Channel(Arc<dyn Fn(Value) + Send + Sync>),
}
