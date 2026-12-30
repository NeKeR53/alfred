//! Le contrat du domaine (`api`), tenu par son propre code.

use std::sync::Arc;

use serde_json::Value;

use crate::error::AppResult;
use crate::ports::Ports;
use crate::space::api::{SpaceDatabase, SqlParam};
use crate::space::types::{MigrationProblem, Space};

struct Database;

impl SpaceDatabase for Database {
    fn run_as(&self, space: &Space, module: &str, actor: &str, sql: &str, parameters: &[SqlParam], write: bool) -> AppResult<Value> {
        let parameters: Vec<_> = parameters.iter().map(crate::space_db::param).collect();
        crate::space_db::run_as(space, module, actor, sql, &parameters, write)
    }

    fn apply_migrations(&self, space: &Space) -> AppResult<Vec<MigrationProblem>> {
        crate::space_db::apply_migrations(space)
    }

    fn drop_module(&self, space: &Space, module: &str) -> AppResult<()> {
        crate::space_db::drop_module(space, module)
    }
}

/// Donne au reste d’Alfred ce que ce domaine sait faire.
pub fn register(ports: &Ports) {
    ports.provide::<dyn SpaceDatabase>(Arc::new(Database));
}
