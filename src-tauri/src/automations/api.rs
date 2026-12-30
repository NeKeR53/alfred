//! Déclencheurs, planning, passages.
//!
//! Le contrat du domaine : ce que les autres peuvent lui demander, et les données échangées. Il ne cite que le noyau et
//! d’autres contrats. Un appelant passe par `state.port::<dyn automations::api::…>()` (`docs/domaines.md`).
#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;

use crate::error::AppResult;
use crate::state::AppState;

/// Une fiche d’agent lisible, vue comme responsable d’automatisations.
#[derive(Debug, Clone)]
pub struct Responsible {
    pub id: String,
    /// Un agent fourni d’office ne répond d’aucune automatisation par sa fiche.
    pub built_in: bool,
    /// Automatisations que la fiche nomme.
    pub triggers: Vec<String>,
}

/// Les automatisations qu’un changement d’état déclenche.
pub trait StateTriggers: Send + Sync {
    /// Automatisations actives déclenchées par un état : `(identifiant, { name, params, instance })`.
    fn watched_states(&self, state: &AppState) -> Vec<(String, Value)>;
    /// Un état annoncé a changé : les automatisations qu’il déclenche partent.
    fn state_changed(&self, state: &Arc<AppState>, payload: &Value);
}

/// Lire les automatisations de l’espace.
pub trait AutomationDirectory: Send + Sync {
    /// `(id, nom)`.
    fn names(&self, state: &AppState) -> AppResult<Vec<(String, String)>>;
    /// La liste montrée à un agent : sans secret ni adresse d’appel.
    fn list(&self, state: &AppState) -> AppResult<Value>;
    fn name_of(&self, state: &AppState, id: &str) -> Option<String>;
    /// Échecs pas encore vus, par responsable.
    fn unseen_failures(&self, state: &AppState, agents: &[Responsible]) -> HashMap<String, usize>;
}
