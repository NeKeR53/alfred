//! Déclencheurs, planning, passages.
//!
//! Le contrat du domaine : ce que les autres peuvent lui demander, et les données échangées. Il ne cite que le noyau et
//! d’autres contrats. Un appelant passe par `state.port::<dyn automations::api::…>()` (`docs/domaines.md`).

use std::sync::Arc;

use serde_json::Value;

use crate::kernel::state::AppState;

pub use crate::agents::api::{Dependency, Moved, Responsible};

/// Les automatisations qu’un changement d’état déclenche.
pub trait StateTriggers: Send + Sync {
    /// Automatisations actives déclenchées par un état : `(identifiant, { name, params, instance })`.
    fn watched_states(&self, state: &AppState) -> Vec<(String, Value)>;
    /// Un état annoncé a changé : les automatisations qu’il déclenche partent.
    fn state_changed(&self, state: &Arc<AppState>, payload: &Value);
}

/// Le nom d’une automatisation.
pub trait AutomationDirectory: Send + Sync {
    fn name_of(&self, state: &AppState, id: &str) -> Option<String>;
}

/// Consigne d’un passage sans l’utilisateur : comment lui faire dire un retour.
pub const HOW_TO_TELL: &str = "Si l’utilisateur doit savoir quelque chose (un résultat demandé, une décision à prendre, un problème), appelle une seule fois, à la fin, `alfred notify \"<titre court>\" --body \"<l’essentiel>\"` : Alfred le lui montre, sans voix. Ajoute `--say \"<une phrase>\"` seulement s’il a demandé à cette automatisation de lui parler. Il doit lire un contenu (mail, ticket, document, long rapport) : ajoute `--show \"<le texte entier en Markdown>\"`, ou `--show rapport.md`, « Ouvrir » le montre en grand. Rien à attendre : le passage finit normalement. Une action à valider (envoyer la réponse que tu as préparée) : à la place, `alfred ask_user` avec l’élément à montrer (`show` : destinataire, texte entier, `action` « Envoyer »), puis termine ton tour ; tu recevras la réponse dans ton fil. Rien de neuf : n’appelle ni l’un ni l’autre. Tu n’as pas pu faire ton travail (connexion refusée, script introuvable, accès manquant) : n’écris pas de compte rendu, appelle `alfred notify \"<la cause en une phrase>\" --failed`, puis termine ton tour : Alfred le montre comme une erreur, une seule fois tant que ça dure.";

pub const MAX_QUESTION: usize = 120;

pub const MAX_CONTEXT: usize = 40;

pub const MAX_TITLE: usize = 50;

pub const MAX_CHOICES: usize = 4;

pub const MAX_LABEL: usize = 20;
