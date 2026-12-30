//! Le contrat du domaine (`api`), tenu par son propre code.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde_json::Value;

use super::api::{Block, Models, Ocr, Options, Reading, Showing, Source, Writing};
use crate::error::AppResult;
use crate::ports::Ports;
use crate::state::AppState;

struct Reader;

impl Reading for Reader {
    fn read(&self, state: &AppState, file: &Source<'_>, ocr_only: bool) -> AppResult<Value> {
        super::read_for_agent(state, file, ocr_only)
    }

    fn extract(&self, file: &Source<'_>, ocr: Option<&dyn Ocr>) -> AppResult<Value> {
        super::extract_text(&super::info_of(file), file.bytes, ocr, Ok(None))
    }

    fn local_ocr<'a>(&self, state: &'a AppState) -> Option<Box<dyn Ocr + 'a>> {
        crate::ocr::reader(state).map(|local| Box::new(local) as Box<dyn Ocr>)
    }
}

struct Writer;

impl Writing for Writer {
    fn pdf(&self, title: Option<&str>, blocks: &[Block]) -> Vec<u8> {
        super::render_pdf(title, blocks)
    }

    fn docx(&self, title: Option<&str>, blocks: &[Block]) -> AppResult<Vec<u8>> {
        crate::office::render_docx(title, blocks)
    }
}

struct Viewer;

impl Showing for Viewer {
    fn pages(&self, path: &Path, from: usize, options: &Options<'_>) -> AppResult<Value> {
        crate::document_pages::pages(path, from, options)
    }

    fn as_pdf(&self, path: &Path, options: &Options<'_>) -> AppResult<Option<PathBuf>> {
        crate::document_pages::as_pdf(path, options)
    }
}

struct LocalModels;

impl Models for LocalModels {
    fn ocr_status(&self, state: &AppState) -> Value {
        crate::ocr::model_status(state)
    }

    fn download_ocr(&self, state: &Arc<AppState>) -> AppResult<Value> {
        crate::ocr::download(state.clone()).map(|()| crate::ocr::model_status(state))
    }

    fn vision_ready(&self, state: &AppState) -> bool {
        crate::vision::available() && crate::vision::model_status(state)["status"] == "ready"
    }

    fn vision_command<'a>(&'a self, state: &'a Arc<AppState>, command: &'a str, args: &'a Value) -> BoxFuture<'a, Option<AppResult<Value>>> {
        Box::pin(crate::vision::handle(state, command, args))
    }
}

/// Donne au reste d’Alfred ce que ce domaine sait faire.
pub fn register(ports: &Ports) {
    ports.provide::<dyn Reading>(Arc::new(Reader));
    ports.provide::<dyn Writing>(Arc::new(Writer));
    ports.provide::<dyn Showing>(Arc::new(Viewer));
    ports.provide::<dyn Models>(Arc::new(LocalModels));
}
