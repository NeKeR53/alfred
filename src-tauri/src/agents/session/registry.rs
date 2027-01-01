//! Le registre des sessions ouvertes, et ce qu’on en lit.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use super::folder_news::FolderNews;
use super::memory::Memory;
use super::{Autonomy, Driver, Harness, Sink};
use crate::agents::event::{HarnessEvent, PlanStep};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

pub(super) struct Entry {
    pub(super) driver: Arc<dyn Driver>,
    pub(super) token: Option<String>,
    /// Pour les cartes qu’Alfred ajoute lui-même au tour en cours (accord d’une écriture de Code Mode).
    pub(super) sink: Sink,
    /// Autonomie donnée au harnais : les accords d’Alfred la suivent (`consents.rs`).
    pub(super) autonomy: Autonomy,
    /// Dossier de travail de la conversation : celui d’une coordinatrice implicite (`delegation.rs`).
    pub(super) cwd: String,
    /// Harnais, modèle et effort reçus par le CLI : ses délégués les reprennent (`delegation.rs`).
    pub(super) harness: Harness,
    /// Interface qui a ouvert la session (`StartOptions::owner`).
    pub(super) owner: Option<String>,
    /// Tour en cours, ou le dernier : ce que l’agent confie retient d’où vient la demande (AP-80).
    pub(super) turn: Mutex<Option<String>>,
    /// Ce que l’agent sait de l’utilisateur (`memory::facts`) ; `None` : appel unique, page, passage ou tâche confiée, où
    /// l’utilisateur ne parle pas.
    pub(super) memory: Option<Memory>,
    /// Dossiers de la fiche changés depuis que l’agent les a appris : dits avec le prochain message.
    pub(super) folders: Mutex<Option<FolderNews>>,
}

impl Entry {
    /// Conversation de la session, par le jeton de ses outils ; `None` : appel unique.
    pub(super) fn conversation(&self) -> Option<String> {
        self.sink.state.agent_tokens.lock().ok()?.get(self.token.as_ref()?).cloned()
    }
}

/// Session ouverte pour `conversation`, retrouvée par le jeton de ses outils.
pub(super) fn entry_of(state: &AppState, conversation: &str) -> Option<Arc<Entry>> {
    let tokens = state.agent_tokens.lock().ok()?;
    let all = sessions().lock().ok()?;
    all.values()
        .find(|entry| entry.token.as_ref().and_then(|token| tokens.get(token)).map(String::as_str) == Some(conversation))
        .cloned()
}

/// Pose le plan de l’agent dans le tour en cours de la conversation, comme une liste de tâches du harnais. `false` :
/// aucune session ouverte pour cette conversation.
pub fn post_plan(state: &AppState, conversation: &str, steps: Vec<PlanStep>) -> bool {
    let Some(entry) = entry_of(state, conversation) else { return false };
    entry.sink.emit(HarnessEvent::Plan { steps });
    true
}

/// Dossier de travail de la session ouverte pour `conversation`.
pub fn cwd_of(state: &AppState, conversation: &str) -> Option<String> {
    entry_of(state, conversation).map(|entry| entry.cwd.clone())
}

/// Autonomie de la session ouverte pour `conversation` ; `None` sans session.
pub fn autonomy_of(state: &AppState, conversation: &str) -> Option<Autonomy> {
    entry_of(state, conversation).map(|entry| entry.autonomy)
}

/// Harnais, modèle et effort de la session ouverte pour `conversation` : ceux que son CLI a reçus. `None` sans
/// session.
pub fn harness_of(state: &AppState, conversation: &str) -> Option<Harness> {
    entry_of(state, conversation).map(|entry| entry.harness.clone())
}

/// Tour de la conversation auquel l’agent travaille (`TASK_TURN`, `MISSION_TURN`… de la coquille) ; `None` sans session.
pub fn turn_of(state: &AppState, conversation: &str) -> Option<String> {
    entry_of(state, conversation).and_then(|entry| entry.turn.lock().ok()?.clone())
}

/// Interface qui tient la session ouverte pour `conversation` ; `None` sans session ou sans interface connue.
pub fn owner_of(state: &AppState, conversation: &str) -> Option<String> {
    entry_of(state, conversation).and_then(|entry| entry.owner.clone())
}

pub(super) fn sessions() -> &'static Mutex<HashMap<String, Arc<Entry>>> {
    static SESSIONS: OnceLock<Mutex<HashMap<String, Arc<Entry>>>> = OnceLock::new();
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn gone() -> AppError {
    AppError::new("La session de l’agent n’est plus disponible.")
}

pub(super) fn entry(handle: &str) -> AppResult<Arc<Entry>> {
    sessions().lock().map_err(|_| gone())?.get(handle).cloned().ok_or_else(gone)
}
