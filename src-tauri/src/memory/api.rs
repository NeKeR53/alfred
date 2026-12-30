//! Ce qu’Alfred retient.
//!
//! Le contrat du domaine : ce que les autres peuvent lui demander, et les données échangées. Il ne cite que le noyau et
//! d’autres contrats. Un appelant passe par `state.port::<dyn memory::api::…>()` (`docs/domaines.md`).

#![allow(dead_code)]

use std::fs;
use std::path::Path;

use chrono::{DateTime, Local};
use serde_json::Value;

use crate::error::AppResult;
use crate::state::AppState;

/// Source des notes de l’agent (pas un module de l’espace).
pub const AGENT_SOURCE: &str = "agent";
/// Anciens échanges du fil d’un agent, un fichier par archive : `echanges/<agent>/<archive>.md` (AP-122).
pub const EXCHANGES_DIR: &str = "echanges";

/// Ce qu’Alfred sait, pour les agents.
pub trait Recall: Send + Sync {
    /// Recherche dans la mémoire (`query`, `limit`, filtres) ; rend `hits`.
    fn search(&self, state: &AppState, args: &Value) -> AppResult<Value>;
    /// Ce qu’un agent reçoit avec un message : quand retenir, et les souvenirs actuels.
    fn context(&self, state: &AppState, source: &str) -> AppResult<String>;
    /// Retient ou oublie un fait durable sur l’utilisateur (outil `memory_fact`).
    fn keep_fact(&self, state: &AppState, source: &str, args: &Value) -> AppResult<Value>;
}

/// Ce qui entre dans la mémoire, et en sort. Rien n’est écrit pour une source coupée.
pub trait Keeping: Send + Sync {
    /// La mémoire garde-t-elle, maintenant, ce qui vient de cette source ?
    fn notes(&self, state: &AppState, source: &str) -> AppResult<bool>;
    /// Rend le fichier écrit, pour le remplacer ou l’oublier ; `None` : rien d’écrit.
    fn remember(&self, state: &AppState, entry: &Entry) -> AppResult<Option<String>>;
    /// Oublie une entrée rendue par `remember` ; déjà retirée, rien à faire.
    fn forget_entry(&self, state: &AppState, relative: &str) -> AppResult<()>;
    /// Un module a publié un événement ; une panne de la mémoire ne fait pas échouer la publication.
    fn capture_event(&self, state: &AppState, module: &str, event: &str, payload: &Value);
    fn has_file(&self, state: &AppState, relative: &str) -> AppResult<bool>;
    /// Garde les anciens échanges d’un agent : la recherche les trouve, l’agent les lit.
    fn keep_exchanges(&self, state: &AppState, source: &str, relative: &str, title: &str, month: &str, body: &str) -> AppResult<()>;
    fn drop_file(&self, state: &AppState, relative: &str) -> AppResult<()>;
}

/// Les choix de l’utilisateur sur sa mémoire.
pub trait Choices: Send + Sync {
    /// L’interrupteur « noté » de cette source (sans tenir compte d’une pause).
    fn noted(&self, state: &AppState, source: &str) -> AppResult<bool>;
    fn set_noted(&self, state: &AppState, source: &str, noted: bool) -> AppResult<()>;
    /// Les services en ligne peuvent-ils travailler pour la mémoire ?
    fn uses_online(&self, state: &AppState) -> AppResult<bool>;
    /// L’utilisateur vient de choisir le modèle qui range.
    fn allow_online(&self, state: &AppState) -> AppResult<()>;
}

/// L’index de recherche de la mémoire.
pub trait Index: Send + Sync {
    /// Une recherche a-t-elle des vecteurs à lire ?
    fn has_vectors(&self, state: &AppState) -> bool;
    fn vector_model(&self, state: &AppState) -> AppResult<Option<String>>;
    /// L’index est à mettre à jour.
    fn refresh(&self);
}

/// Ce qu’un module, l’agent ou l’utilisateur demande de mémoriser.
#[derive(Debug, Clone)]
pub struct Entry {
    /// Source : l’identifiant d’un module de l’espace, ou `agent`.
    pub module: String,
    /// Type d’événement (`reunion-terminee`, `note`…).
    pub kind: String,
    pub title: String,
    pub at: DateTime<Local>,
    pub people: Vec<String>,
    pub project: Option<String>,
    /// Corps en Markdown : résumé, lignes `- [decision] …`, `- [action] …`, `- [fait] …`.
    pub body: String,
    /// Texte brut (transcription, texte lu par l’OCR), purgé après la durée de conservation.
    pub raw: Option<String>,
    /// D’où vient le contenu : `evenement`, `note`, `agent`…
    pub source: String,
}

/// Écrit un fichier en entier, par un fichier temporaire : une coupure ne laisse jamais un fichier à moitié écrit.
pub fn write_atomic(path: &Path, content: &str) -> AppResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    crate::atomic::write(path, content.as_bytes(), false)?;
    Ok(())
}
