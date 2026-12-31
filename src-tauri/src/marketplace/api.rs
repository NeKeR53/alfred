//! Partager et mettre à jour des modules.
//!
//! Le contrat du domaine : ce que les autres peuvent lui demander, et les données échangées. Il ne cite que le noyau et
//! d’autres contrats. Un appelant passe par `state.port::<dyn marketplace::api::…>()` (`docs/domaines.md`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::kernel::space::{Origin, Publication};
use crate::space::api::{ModuleManifest, PageDecl};

// ---------------------------------------------------------------------------------------------------------------
// Modules partagés
// ---------------------------------------------------------------------------------------------------------------

// ---------------------------------------------------------------------------------------------------------------
// `alfred.lock.json`
// ---------------------------------------------------------------------------------------------------------------

pub use crate::skills::api::SKIPPED;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Entry {
    /// Module importé d’un marketplace.
    #[serde(rename = "import", skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    /// Module développé ici : sa dernière publication sur chaque marketplace.
    #[serde(rename = "publications", skip_serializing_if = "Vec::is_empty")]
    pub published: Vec<Publication>,
}

/// Contenu d’un dossier de module : chemin relatif (barres obliques) → octets.
pub type Files = BTreeMap<String, Vec<u8>>;

// ---------------------------------------------------------------------------------------------------------------
// Politique de mise à jour
// ---------------------------------------------------------------------------------------------------------------

pub use crate::skills::api::Policy;

// ---------------------------------------------------------------------------------------------------------------
// Ce que les marketplaces demandent aux autres
// ---------------------------------------------------------------------------------------------------------------

/// La relecture d’une page agent, avant de la publier.
pub trait PageAgents: Send + Sync {
    /// Ce qui ne va pas dans la déclaration ; `exists(module, fonction)` dit si une fonction d’un module est là.
    fn page_problems(&self, module: &ModuleManifest, page: &PageDecl, exists: &dyn Fn(&str, &str) -> bool) -> Vec<String>;
}
