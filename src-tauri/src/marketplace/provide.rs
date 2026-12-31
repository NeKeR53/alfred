//! Le contrat du domaine (`api`), tenu par son propre code.

use crate::space::api::plugs::{plugs, InstalledFrom};
use std::path::Path;
use std::sync::Arc;


use super::api::*;
use crate::skills::api::UpdatePolicies;
use crate::studio::api::PublishedSources;
use crate::kernel::error::AppResult;
use crate::kernel::ports::Ports;
use crate::kernel::space::{Origin, Publication, Space};
use crate::kernel::state::AppState;
use crate::{marketplace::module_lock, marketplace::update_policy};

struct Shared;

impl PublishedSources for Shared {
    fn addresses(&self, state: &AppState) -> AppResult<Vec<(String, String)>> {
        super::addresses(state)
    }

    fn changed_files_since(&self, state: &AppState, space: &Space, module: &str, url: &str, commit: &str) -> Option<Vec<String>> {
        super::changed_files_since(state, space, module, url, commit)
    }
}

struct Lockfile;

impl ModuleOrigins for Lockfile {
    fn forget(&self) {
        module_lock::forget();
    }

    fn entry(&self, root: &Path, module: &str) -> Option<Entry> {
        module_lock::entry(root, module)
    }

    fn record(&self, root: &Path, module: &str, origin: Option<&Origin>, published: &[Publication]) -> AppResult<()> {
        module_lock::record(root, module, origin, published)
    }

    fn migrate_module(&self, root: &Path, module: &str, reference: &dyn Fn(&str, &str) -> Option<Files>) -> AppResult<bool> {
        module_lock::migrate_module(root, module, reference)
    }
}

impl InstalledFrom for Lockfile {
    fn forget(&self) {
        ModuleOrigins::forget(self);
    }

    fn entry(&self, root: &Path, module: &str) -> Option<(Option<Origin>, Vec<Publication>)> {
        ModuleOrigins::entry(self, root, module).map(|entry| (entry.origin, entry.published))
    }

    fn record(&self, root: &Path, module: &str, origin: Option<&Origin>, published: &[Publication]) -> AppResult<()> {
        ModuleOrigins::record(self, root, module, origin, published)
    }

    fn migrate_module(&self, root: &Path, module: &str) -> AppResult<bool> {
        ModuleOrigins::migrate_module(self, root, module, &|_, _| None)
    }
}

struct Policies;

impl UpdatePolicies for Policies {
    fn of_skill(&self, space: &Space, skill: &str, marketplace: Option<&str>) -> Policy {
        update_policy::of_skill(space, skill, marketplace)
    }

    fn of_marketplace(&self, space: &Space, kind: &str, id: Option<&str>) -> Policy {
        update_policy::of_marketplace(space, kind, id)
    }

    fn hold_after_rollback(&self, space: &Space, kind: &str, id: &str, current: Policy) -> AppResult<()> {
        update_policy::hold_after_rollback(space, kind, id, current)
    }
}

/// Donne au reste d’Alfred ce que ce domaine sait faire.
pub fn register(ports: &Ports) {
    ports.provide::<dyn PublishedSources>(Arc::new(Shared));
    ports.provide::<dyn ModuleOrigins>(Arc::new(Lockfile));
    plugs().provide::<dyn InstalledFrom>(Arc::new(Lockfile));
    ports.provide::<dyn UpdatePolicies>(Arc::new(Policies));
}
