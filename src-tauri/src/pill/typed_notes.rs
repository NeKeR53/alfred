//! Ce qui a été saisi sur ce qui est montré, en attendant le message.

use serde::Deserialize;
use serde_json::{Value};



/// Ce que la fenêtre dit d’un message tapé par l’utilisateur.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Typed {
    pub conversation: String,
    /// L’agent de cette conversation.
    pub agent: String,
    /// C’est le fil de cet agent.
    #[serde(default)]
    pub thread: bool,
    /// Début du dernier tour, avant ce message.
    #[serde(default)]
    pub since: i64,
    pub text: String,
}

/// Ce que l’agent doit lire avec le prochain message de ce fil.
#[derive(Debug, Clone)]
pub(super) struct Note {
    pub(super) conversation: String,
    pub(super) context: Value,
}
