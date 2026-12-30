//! Le contrat du domaine (`api`), tenu par son propre code.

use std::sync::Arc;

use serde_json::Value;

use crate::kernel::error::AppResult;
use crate::kernel::ports::Ports;
use crate::space::api::{SpaceDatabase, SqlParam};
use crate::kernel::space::Space;

struct Database;

impl SpaceDatabase for Database {
    fn run_as(&self, space: &Space, module: &str, actor: &str, sql: &str, parameters: &[SqlParam], write: bool) -> AppResult<Value> {
        let parameters: Vec<_> = parameters.iter().map(crate::space::space_db::param).collect();
        crate::space::space_db::run_as(space, module, actor, sql, &parameters, write)
    }

    fn drop_module(&self, space: &Space, module: &str) -> AppResult<()> {
        crate::space::space_db::drop_module(space, module)
    }
}

/// Donne au reste d’Alfred ce que ce domaine sait faire.
pub fn register(ports: &Ports) {
    ports.provide::<dyn SpaceDatabase>(Arc::new(Database));
}
