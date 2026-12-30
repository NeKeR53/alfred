//! Le contrat du domaine (`api`), tenu par son propre code.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde_json::Value;

use super::api::{Code, Creation, Diagnostic, Example, Mockups, Trials};
use crate::error::AppResult;
use crate::ports::Ports;
use crate::state::AppState;

struct Creating;

impl Creation for Creating {
    fn require<'a>(&'a self, state: &'a Arc<AppState>) -> BoxFuture<'a, AppResult<()>> {
        Box::pin(crate::creator_access::require(state))
    }

    fn blocked_notice(&self, state: &AppState) -> Option<String> {
        crate::creator_access::notice(state)
    }

    fn marketplaces_changed(&self, state: &Arc<AppState>, command: &str, args: &Value) {
        crate::creator_access::follow(state, command, args);
    }

    fn component_cards(&self, query: &str) -> Option<String> {
        crate::composants::cards(query)
    }

    fn component_files(&self) -> Vec<(String, String)> {
        crate::composants::files()
    }
}

struct Trying;

impl Trials for Trying {
    fn examples_on(&self, state: &AppState, module: &str) -> bool {
        crate::examples::is_on(state, module)
    }

    fn answer_from_examples(&self, state: &AppState, reference: &str, examples: &[Example<'_>], input: &Value, caller: &str) -> AppResult<Value> {
        crate::examples::respond_with(state, reference, examples, input, caller)
    }

    fn run_test<'a>(&'a self, state: &'a Arc<AppState>, reference: &'a str, test: &'a str) -> BoxFuture<'a, AppResult<Value>> {
        Box::pin(crate::function_tests::run(state, reference, test, false, None))
    }
}

struct Compiling;

impl Code for Compiling {
    fn compile(&self, source: &str, file_name: &str, depth: usize, libraries: &BTreeMap<String, String>) -> Result<String, Vec<Diagnostic>> {
        crate::transpile::transpile_in(source, file_name, depth, libraries)
    }

    fn errors(&self, source: &str, file_name: &str, depth: usize, libraries: &BTreeMap<String, String>) -> Vec<Diagnostic> {
        crate::transpile::errors_in(source, file_name, depth, libraries)
    }

    fn libraries(&self, module_dir: &Path) -> BTreeMap<String, String> {
        crate::libraries::entries(module_dir)
    }

    fn altered_libraries(&self, module_dir: &Path) -> Vec<String> {
        crate::libraries::altered_files(module_dir)
    }
}

struct Judging;

impl Mockups for Judging {
    fn title_of_image(&self, state: &AppState, image: &Path) -> AppResult<Option<String>> {
        crate::mockup_gate::title_of_image(state, image)
    }

    fn judged_by_image(&self, state: &AppState, image: &Path, accepted: bool) -> AppResult<()> {
        crate::mockup_gate::judged_by_image(state, image, accepted)
    }

    fn forget(&self, state: &AppState, conversation: &str) -> AppResult<()> {
        let db = state.app_db()?;
        crate::mockup_gate::forget(&db, conversation)
    }
}

/// Donne au reste d’Alfred ce que ce domaine sait faire.
pub fn register(ports: &Ports) {
    ports.provide::<dyn Creation>(Arc::new(Creating));
    ports.provide::<dyn Trials>(Arc::new(Trying));
    ports.provide::<dyn Code>(Arc::new(Compiling));
    crate::space::api::plugs::CODE.plug(Arc::new(Compiling));
    ports.provide::<dyn Mockups>(Arc::new(Judging));
}
