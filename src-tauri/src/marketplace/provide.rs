//! Le contrat du domaine (`api`), tenu par son propre code.

use std::path::Path;
use std::sync::Arc;

use serde_json::Value;

use super::api::*;
use crate::error::AppResult;
use crate::ports::Ports;
use crate::space::types::{Origin, Publication, Space};
use crate::state::AppState;
use crate::{module_lock, update_policy};

struct Shared;

impl SharedModules for Shared {
    fn addresses(&self, state: &AppState) -> AppResult<Vec<(String, String)>> {
        super::addresses(state)
    }

    fn updates(&self, state: &AppState) -> AppResult<Value> {
        super::updates(state)
    }

    fn publications(&self, state: &AppState) -> AppResult<Value> {
        super::publications(state)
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
    ports.provide::<dyn SharedModules>(Arc::new(Shared));
    ports.provide::<dyn ModuleOrigins>(Arc::new(Lockfile));
    crate::space::api::plugs::ORIGINS.plug(Arc::new(Lockfile));
    ports.provide::<dyn UpdatePolicies>(Arc::new(Policies));
}
