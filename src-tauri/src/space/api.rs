//! L’espace de travail : ses modules, ses pages, son menu, sa base, ses photos et ses copies.
//!
//! Le contrat du domaine : ce que les autres peuvent lui demander, et les données échangées. Il ne cite que le noyau et
//! d’autres contrats. Un appelant passe par `state.port::<dyn space::api::…>()` (`docs/domaines.md`).

#![allow(dead_code, unused_imports)]

pub mod coquille;

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::error::AppResult;
use crate::space::types::{MigrationProblem, Space};

// Les données de `alfred.json`, de `module.json` et de la vue calculée. Définies à côté (`manifest.rs`, `resolved.rs`,
// `pages.rs`) : elles portent encore des types d’autres domaines et viendront ici quand leurs contrats les offriront.
pub use super::{
    imported_refusal, AiDefault, AiNeed, AiRecommended, Effect, EntityDecl, EventDecl, Expect, FunctionDecl,
    FunctionExample, FunctionTest, IndexDecl, InstancesAs, Layout, ModuleManifest, ModuleSummary, PageDecl, PanelRole,
    ParamDecl, PlaceTarget, Placement, PythonDecl, RefreshDecl, RefreshMode, Requirement, ResolvedFunction, ResolvedPage,
    Runtime, ScheduleDecl, SectionDecl, SetupDecl, Snapshot, SpaceManifest, StateDecl, StateParam, SubscriptionDecl,
    SyncDecl, TestTarget, Uses, WebhookDecl,
};

/// Le menu de l’utilisateur, vu des comptes.
pub trait Menu: Send + Sync {
    /// Services (leurs identifiants) dont un compte peut servir au besoin `need` du module : le sien d’abord.
    fn compatible_services(&self, space: &Space, module: &str, need: &str) -> Vec<String>;
}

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
    /// Passe les migrations en attente de tous les modules ; rend celles en échec.
    fn apply_migrations(&self, space: &Space) -> AppResult<Vec<MigrationProblem>>;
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

pub fn write_json<T: Serialize>(path: &Path, value: &T) -> AppResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut text = serde_json::to_string_pretty(value)?;
    text.push('\n');
    // Un lien symbolique reste un lien : c’est le fichier qu’il désigne qui est remplacé.
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    crate::atomic::write(&target, text.as_bytes(), false)?;
    Ok(())
}

pub fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

pub fn code_fingerprint(dir: &Path) -> String {
    code_fingerprint_without(dir, &[])
}

/// Empreinte du code d’un module sans les fichiers `skipped` (chemins complets).
pub fn code_fingerprint_without(dir: &Path, skipped: &[PathBuf]) -> String {
    use std::hash::{Hash, Hasher};
    fn walk(dir: &Path, base: &Path, skipped: &[PathBuf], hasher: &mut std::collections::hash_map::DefaultHasher) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let path = entry.path();
            if skipped.contains(&path) {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            path.strip_prefix(base).unwrap_or(&path).hash(hasher);
            if meta.is_dir() {
                walk(&path, base, skipped, hasher);
                continue;
            }
            meta.len().hash(hasher);
            if let Ok(modified) = meta.modified() {
                modified.hash(hasher);
            }
        }
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    walk(dir, dir, skipped, &mut hasher);
    format!("{:016x}", hasher.finish())
}
