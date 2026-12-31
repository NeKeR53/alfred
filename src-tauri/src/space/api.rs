//! L’espace de travail : ses modules, ses pages, son menu, sa base, ses photos et ses copies.
//!
//! Le contrat du domaine : ce que les autres peuvent lui demander, et les données échangées. Il ne cite que le noyau et
//! d’autres contrats. Un appelant passe par `state.port::<dyn space::api::…>()` (`docs/domaines.md`).


// La base de l’espace attend ses appelants des autres domaines.

pub mod coquille;
mod manifest;
pub mod plugs;
mod resolved;

pub use manifest::*;
pub use resolved::*;

use serde::Serialize;
use serde_json::Value;

use crate::kernel::error::AppResult;
use crate::kernel::space::Space;

/// Délai maximal d’un appel, comme pour une fonction TypeScript.
pub const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

/// Une valeur passée à une requête de la base de l’espace.
#[derive(Debug, Clone, PartialEq)]
pub enum SqlParam {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

/// La base de l’espace pour le compte d’un module. Une connexion à ses propres tables : `Space::open_database`.
pub trait SpaceDatabase: Send + Sync {
    /// Une requête limitée aux tables du module, écritures signées `actor` : les lignes lues, ou le nombre de lignes
    /// touchées.
    fn run_as(&self, space: &Space, module: &str, actor: &str, sql: &str, parameters: &[SqlParam], write: bool) -> AppResult<Value>;
    /// Supprime les tables, les index, l’historique et les fichiers d’un module désinstallé.
    fn drop_module(&self, space: &Space, module: &str) -> AppResult<()>;
}

/// Oublie dans le menu ce qui vient d’un module retiré.
pub fn forget_module(manifest: &mut SpaceManifest, module: &str) {
    let prefix = format!("{module}/");
    if let Some(menu) = manifest.layout.menu.as_mut() {
        for entry in menu.iter_mut() {
            entry.tabs.retain(|tab| !tab.page.starts_with(&prefix));
        }
        menu.retain(|entry| !entry.tabs.is_empty() && !entry.section.starts_with(&prefix));
    }
    manifest.layout.menu_templates.retain(|template| !template.starts_with(&prefix));
    manifest.created_sections.retain(|section| section.module != module);
}

/// Réécrit les références du menu après une fusion ou une scission de modules.
pub fn rewrite(manifest: &mut SpaceManifest, map: &dyn Fn(&str) -> String) {
    if let Some(menu) = manifest.layout.menu.as_mut() {
        for entry in menu.iter_mut() {
            entry.id = map(&entry.id);
            entry.section = map(&entry.section);
            for tab in entry.tabs.iter_mut() {
                tab.id = map(&tab.id);
                tab.page = map(&tab.page);
            }
        }
    }
    manifest.layout.menu_templates = manifest.layout.menu_templates.iter().map(|template| map(template)).collect();
}

/// Demandeur d’un accès, tel que la coquille l’identifie : `{ kind, module, reference }`.
#[derive(Debug, Clone, Default, serde::Deserialize, serde::Serialize)]
pub struct Subject {
    /// `page`, `panel`, `function`.
    pub kind: String,
    pub module: String,
    /// `module/page` ou `module/fonction`.
    pub reference: String,
    /// Instance d’un client que montre la page (section par instance). Les accords ne dépendent pas d’elle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
    /// Comptes de la page qui a appelé la fonction, par besoin (`jira` → `acme`) : `client("jira")` vise d’office le
    /// sien. Les accords ne dépendent pas d’eux.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub accounts: std::collections::BTreeMap<String, String>,
    /// Le demandeur montre des données d’exemple (page ou fonction appelée depuis une page en mode exemple) : la
    /// coquille le fixe, jamais le cadre. Aucune requête ne part alors vers un service.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub examples: bool,
}

impl Subject {
    /// Clé de mémorisation : un panneau partage les accords de sa page, une fonction a les siens.
    pub fn key(&self) -> String {
        let kind = if self.kind == "function" { "function" } else { "page" };
        format!("{kind}:{}", self.reference)
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostic {
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<u32>,
}
