//! Déclencheurs, planning, passages.
//!
//! Le contrat du domaine : ce que les autres peuvent lui demander, et les données échangées. Il ne cite que le noyau et
//! d’autres contrats. Un appelant passe par `state.port::<dyn automations::api::…>()` (`docs/domaines.md`).

use std::collections::HashMap;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::kernel::error::AppResult;
use crate::kernel::space::Space;
use crate::kernel::state::AppState;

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

/// Une automatisation qui dépend d’un agent, et pourquoi.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Dependency {
    pub id: String,
    pub name: String,
    pub active: bool,
    pub continuous: bool,
    /// `owner` : il en répond ; `script` : elle lance un script de son carnet ; `launch` : son script le lance ;
    /// `card` : sa fiche la nomme.
    pub because: Vec<&'static str>,
}

/// Ce qu’un retrait change sur une automatisation, et de quoi le défaire.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Moved {
    pub id: String,
    pub name: String,
    pub before: Value,
    pub after: Value,
}

/// Les automatisations d’un agent qu’on retire : elles passent au repreneur ou en pause, jamais effacées.
pub trait Handover: Send + Sync {
    /// Celles qui dépendent de `agent` ; `card` : celles que nomme sa fiche. Se lit avant que la fiche parte.
    fn dependencies(&self, state: &AppState, space: &Space, agent: &str, card: &[String]) -> AppResult<Vec<Dependency>>;
    /// Passe `depending` au repreneur (scripts renommés selon `renames`), ou les met en pause sans lui.
    fn hand_over(&self, state: &AppState, space: &Space, heir: Option<&str>, depending: &[Dependency], renames: &HashMap<String, String>) -> AppResult<Vec<Moved>>;
    /// Rend les automatisations comme avant le retrait ; dit celles qui sont laissées telles quelles.
    fn take_back(&self, state: &AppState, space: &Space, moved: &[Moved]) -> AppResult<Vec<String>>;
    /// Coupe le passage en cours de ces automatisations ; rend celles qui tournaient.
    fn stop_all<'a>(&'a self, state: &'a Arc<AppState>, space: &'a Space, ids: &'a [String]) -> BoxFuture<'a, Vec<String>>;
}

/// Consigne d’un passage sans l’utilisateur : comment lui faire dire un retour.
pub const HOW_TO_TELL: &str = "Si l’utilisateur doit savoir quelque chose (un résultat demandé, une décision à prendre, un problème), appelle une seule fois, à la fin, `alfred notify \"<titre court>\" --body \"<l’essentiel>\"` : Alfred le lui montre, sans voix. Ajoute `--say \"<une phrase>\"` seulement s’il a demandé à cette automatisation de lui parler. Il doit lire un contenu (mail, ticket, document, long rapport) : ajoute `--show \"<le texte entier en Markdown>\"`, ou `--show rapport.md`, « Ouvrir » le montre en grand. Rien à attendre : le passage finit normalement. Une action à valider (envoyer la réponse que tu as préparée) : à la place, `alfred ask_user` avec l’élément à montrer (`show` : destinataire, texte entier, `action` « Envoyer »), puis termine ton tour ; tu recevras la réponse dans ton fil. Rien de neuf : n’appelle ni l’un ni l’autre. Tu n’as pas pu faire ton travail (connexion refusée, script introuvable, accès manquant) : n’écris pas de compte rendu, appelle `alfred notify \"<la cause en une phrase>\" --failed`, puis termine ton tour : Alfred le montre comme une erreur, une seule fois tant que ça dure.";

pub const MAX_QUESTION: usize = 120;

pub const MAX_CONTEXT: usize = 40;

pub const MAX_TITLE: usize = 50;

pub const MAX_CHOICES: usize = 4;

pub const MAX_LABEL: usize = 20;
