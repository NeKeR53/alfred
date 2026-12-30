//! Le contrat du domaine (`api`), tenu par son propre code.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde_json::Value;

use super::api::{Block, Models, Ocr, Options, Reading, Showing, Source, Writing};
use crate::kernel::error::AppResult;
use crate::kernel::ports::Ports;
use crate::kernel::state::AppState;

struct Reader;

impl Reading for Reader {
    fn read(&self, state: &AppState, file: &Source<'_>, ocr_only: bool) -> AppResult<Value> {
        super::read_for_agent(state, file, ocr_only)
    }

    fn extract(&self, file: &Source<'_>, ocr: Option<&dyn Ocr>) -> AppResult<Value> {
        super::extract_text(&super::info_of(file), file.bytes, ocr, Ok(None))
    }

    fn local_ocr<'a>(&self, state: &'a AppState) -> Option<Box<dyn Ocr + 'a>> {
        crate::documents::ocr::reader(state).map(|local| Box::new(local) as Box<dyn Ocr>)
    }

    fn read_for_module(&self, state: &AppState, module: &str, file: &Source<'_>, ocr_only: bool) -> AppResult<Value> {
        super::read_for_module(state, module, file, ocr_only)
    }

    fn describe_for_module(&self, state: &AppState, module: &str, file: &Source<'_>) -> AppResult<Value> {
        crate::documents::vision::describe_for_module(state, module, file.bytes, file.sha256)
    }

    fn ask_for_module(&self, state: &AppState, module: &str, image: &[u8], question: &str) -> AppResult<Value> {
        crate::documents::vision::ask_for_module(state, module, image, question)
    }

    fn vision_for_module(&self, state: &AppState, module: &str) -> AppResult<Value> {
        crate::documents::vision::status_for_module(state, module)
    }
}

struct Writer;

impl Writing for Writer {
    fn pdf(&self, title: Option<&str>, blocks: &[Block]) -> Vec<u8> {
        super::render_pdf(title, blocks)
    }

    fn docx(&self, title: Option<&str>, blocks: &[Block]) -> AppResult<Vec<u8>> {
        crate::documents::office::render_docx(title, blocks)
    }

    fn from_command(&self, command: &str, args: &Value) -> AppResult<(String, &'static str, Vec<u8>)> {
        super::render_command(command, args)
    }
}

struct Viewer;

impl Showing for Viewer {
    fn pages(&self, path: &Path, from: usize, options: &Options<'_>) -> AppResult<Value> {
        crate::documents::document_pages::pages(path, from, options)
    }

    fn as_pdf(&self, path: &Path, options: &Options<'_>) -> AppResult<Option<PathBuf>> {
        crate::documents::document_pages::as_pdf(path, options)
    }
}

struct LocalModels;

impl Models for LocalModels {
    fn ocr_status(&self, state: &AppState) -> Value {
        crate::documents::ocr::model_status(state)
    }

    fn download_ocr(&self, state: &Arc<AppState>) -> AppResult<Value> {
        crate::documents::ocr::download(state.clone()).map(|()| crate::documents::ocr::model_status(state))
    }

    fn vision_ready(&self, state: &AppState) -> bool {
        crate::documents::vision::available() && crate::documents::vision::model_status(state)["status"] == "ready"
    }

    fn vision_command<'a>(&'a self, state: &'a Arc<AppState>, command: &'a str, args: &'a Value) -> BoxFuture<'a, Option<AppResult<Value>>> {
        Box::pin(crate::documents::vision::handle(state, command, args))
    }
}

/// Donne au reste d’Alfred ce que ce domaine sait faire.
pub fn register(ports: &Ports) {
    ports.provide::<dyn Reading>(Arc::new(Reader));
    ports.provide::<dyn Writing>(Arc::new(Writer));
    ports.provide::<dyn Showing>(Arc::new(Viewer));
    ports.provide::<dyn Models>(Arc::new(LocalModels));
}
