//! Le contrat du domaine (`api`), tenu par son propre code.

use crate::space::api::plugs::{plugs, ModuleCode};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde_json::Value;

use crate::accounts::api::ExampleData;
use super::api::{Code, Creation, Diagnostic, Mockups, Trials};
use crate::functions::api::{Example, Examples};
use crate::skills::api::{Flaw, Workshop};
use crate::kernel::error::AppResult;
use crate::kernel::ports::Ports;
use crate::kernel::state::AppState;

struct Creating;

impl Creation for Creating {
    fn require<'a>(&'a self, state: &'a Arc<AppState>) -> BoxFuture<'a, AppResult<()>> {
        Box::pin(crate::studio::creator_access::require(state))
    }

    fn blocked_notice(&self, state: &AppState) -> Option<String> {
        crate::studio::creator_access::notice(state)
    }

    fn marketplaces_changed(&self, state: &Arc<AppState>, command: &str, args: &Value) {
        crate::studio::creator_access::follow(state, command, args);
    }
}

struct Trying;

impl Examples for Trying {
    fn examples_on(&self, state: &AppState, module: &str) -> bool {
        crate::studio::examples::is_on(state, module)
    }

    fn answer_from_examples(&self, state: &AppState, reference: &str, examples: &[Example<'_>], input: &Value, caller: &str) -> AppResult<Value> {
        crate::studio::examples::respond_with(state, reference, examples, input, caller)
    }
}

impl Trials for Trying {
    fn examples_on(&self, state: &AppState, module: &str) -> bool {
        crate::studio::examples::is_on(state, module)
    }

    fn run_test<'a>(&'a self, state: &'a Arc<AppState>, reference: &'a str, test: &'a str) -> BoxFuture<'a, AppResult<Value>> {
        Box::pin(crate::studio::function_tests::run(state, reference, test, false, None))
    }
}

struct Compiling;

impl Code for Compiling {
    fn compile(&self, source: &str, file_name: &str, depth: usize, libraries: &BTreeMap<String, String>) -> Result<String, Vec<Diagnostic>> {
        crate::studio::transpile::transpile_in(source, file_name, depth, libraries)
    }

    fn errors(&self, source: &str, file_name: &str, depth: usize, libraries: &BTreeMap<String, String>) -> Vec<Diagnostic> {
        crate::studio::transpile::errors_in(source, file_name, depth, libraries)
    }

    fn libraries(&self, module_dir: &Path) -> BTreeMap<String, String> {
        crate::studio::libraries::entries(module_dir)
    }

    fn altered_libraries(&self, module_dir: &Path) -> Vec<String> {
        crate::studio::libraries::altered_files(module_dir)
    }
}

impl Workshop for Compiling {
    fn require_creation<'a>(&'a self, state: &'a Arc<AppState>) -> BoxFuture<'a, AppResult<()>> {
        Creating.require(state)
    }

    fn compile(&self, source: &str, file_name: &str) -> Result<String, Vec<Flaw>> {
        Code::compile(self, source, file_name, 0, &BTreeMap::new())
            .map_err(|diagnostics| diagnostics.into_iter().map(|diagnostic| Flaw { message: diagnostic.message, line: diagnostic.line, column: diagnostic.column }).collect())
    }

    fn run_test<'a>(&'a self, state: &'a Arc<AppState>, reference: &'a str, test: &'a str) -> BoxFuture<'a, AppResult<Value>> {
        Trying.run_test(state, reference, test)
    }
}

impl ModuleCode for Compiling {
    fn errors(&self, source: &str, file_name: &str, depth: usize, libraries: &BTreeMap<String, String>) -> Vec<Diagnostic> {
        Code::errors(self, source, file_name, depth, libraries)
    }

    fn libraries(&self, module_dir: &Path) -> BTreeMap<String, String> {
        Code::libraries(self, module_dir)
    }
}

struct Judging;

impl Mockups for Judging {
    fn title_of_image(&self, state: &AppState, image: &Path) -> AppResult<Option<String>> {
        crate::studio::mockup_gate::title_of_image(state, image)
    }

    fn judged_by_image(&self, state: &AppState, image: &Path, accepted: bool) -> AppResult<()> {
        crate::studio::mockup_gate::judged_by_image(state, image, accepted)
    }

    fn forget(&self, state: &AppState, conversation: &str) -> AppResult<()> {
        let db = state.app_db()?;
        crate::studio::mockup_gate::forget(&db, conversation)
    }
}

impl ExampleData for Trying {
    fn on(&self, state: &AppState, module: &str) -> bool {
        crate::studio::examples::is_on(state, module)
    }

    fn refusal(&self, client: &str) -> crate::kernel::error::AppError {
        crate::studio::api::blocked(client)
    }
}

/// Donne au reste d’Alfred ce que ce domaine sait faire.
pub fn register(ports: &Ports) {
    ports.provide::<dyn Creation>(Arc::new(Creating));
    ports.provide::<dyn Trials>(Arc::new(Trying));
    ports.provide::<dyn Examples>(Arc::new(Trying));
    ports.provide::<dyn Code>(Arc::new(Compiling));
    plugs().provide::<dyn ModuleCode>(Arc::new(Compiling));
    ports.provide::<dyn Mockups>(Arc::new(Judging));
    ports.provide::<dyn ExampleData>(Arc::new(Trying));
    ports.provide::<dyn Workshop>(Arc::new(Compiling));
}
