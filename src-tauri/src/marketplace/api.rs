//! Partager et mettre à jour des modules.
//!
//! Le contrat du domaine : ce que les autres peuvent lui demander, et les données échangées. Il ne cite que le noyau et
//! d’autres contrats. Un appelant passe par `state.port::<dyn marketplace::api::…>()` (`docs/domaines.md`).

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::kernel::error::AppResult;
use crate::kernel::space::{Origin, Publication, Space};
use crate::kernel::state::AppState;
use crate::space::api::{ModuleManifest, PageDecl};

// ---------------------------------------------------------------------------------------------------------------
// Modules partagés
// ---------------------------------------------------------------------------------------------------------------

/// Les marketplaces, et ce que les modules de l’espace y ont pris ou publié.
pub trait SharedModules: Send + Sync {
    /// Adresses des marketplaces branchés : (nom, adresse git).
    fn addresses(&self, state: &AppState) -> AppResult<Vec<(String, String)>>;

    /// Fichiers du module qui diffèrent du marketplace `url` au commit `commit` ; `None` : contenu illisible.
    fn changed_files_since(&self, state: &AppState, space: &Space, module: &str, url: &str, commit: &str) -> Option<Vec<String>>;
}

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

/// D’où vient chaque module de l’espace, et où il a été publié.
pub trait ModuleOrigins: Send + Sync {
    /// Oublie les fichiers gardés en mémoire.
    fn forget(&self);

    fn entry(&self, root: &Path, module: &str) -> Option<Entry>;

    fn record(&self, root: &Path, module: &str, origin: Option<&Origin>, published: &[Publication]) -> AppResult<()>;

    /// Reprend les informations qu’un ancien `module.json` portait encore. `reference(marketplace, commit)` : les
    /// fichiers publiés, s’ils sont connus.
    fn migrate_module(&self, root: &Path, module: &str, reference: &dyn Fn(&str, &str) -> Option<Files>) -> AppResult<bool>;
}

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
