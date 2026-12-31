//! Le contrat du domaine (`api`), tenu par son propre code.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde_json::{json, Value};

use super::api::{Block, Ocr, Options, Reading, Showing, Source, Writing};
use crate::ai::api::{Capability, LocalEngine};
use crate::kernel::error::{AppError, AppResult};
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

const READERS: [Capability; 2] = [Capability::Ocr, Capability::Vision];

async fn vision(state: &Arc<AppState>, command: &str, args: Value) -> AppResult<Value> {
    crate::documents::vision::handle(state, command, &args).await.unwrap_or(Ok(Value::Null))
}

impl LocalEngine for LocalModels {
    fn capabilities(&self) -> &'static [Capability] {
        &READERS
    }
    fn ready(&self, state: &AppState, capability: Capability) -> bool {
        match capability {
            Capability::Vision => crate::documents::vision::available() && crate::documents::vision::model_status(state)["status"] == "ready",
            _ => crate::documents::ocr::model_status(state)["status"] == "ready",
        }
    }
    fn status(&self, state: &AppState, capability: Capability) -> Option<Value> {
        (capability == Capability::Ocr).then(|| crate::documents::ocr::model_status(state))
    }
    fn offer<'a>(&'a self, state: &'a Arc<AppState>, capability: Capability) -> BoxFuture<'a, AppResult<Value>> {
        Box::pin(async move {
            if capability == Capability::Vision {
                return vision(state, "vision.model", Value::Null).await;
            }
            let state = state.clone();
            tokio::task::spawn_blocking(move || crate::documents::ocr::model_status(&state)).await.map_err(|_| AppError::new("L’état du modèle n’a pas pu être lu."))
        })
    }
    fn serve<'a>(&'a self, state: &'a Arc<AppState>, capability: Capability, model: &'a str) -> BoxFuture<'a, AppResult<()>> {
        Box::pin(async move {
            if capability == Capability::Vision {
                vision(state, "vision.use", json!({ "level": model })).await?;
            }
            Ok(())
        })
    }
    fn download<'a>(&'a self, state: &'a Arc<AppState>, capability: Capability, model: &'a str) -> BoxFuture<'a, Option<AppResult<Value>>> {
        Box::pin(async move {
            if capability == Capability::Vision {
                return crate::documents::vision::handle(state, "vision.download", &json!({ "level": model })).await;
            }
            Some(crate::documents::ocr::download(state.clone()).map(|()| crate::documents::ocr::model_status(state)))
        })
    }
    fn remove<'a>(&'a self, state: &'a Arc<AppState>, capability: Capability, model: &'a str) -> BoxFuture<'a, Option<AppResult<Value>>> {
        Box::pin(async move {
            if capability != Capability::Vision {
                return None;
            }
            crate::documents::vision::handle(state, "vision.remove", &json!({ "level": model })).await
        })
    }
}

/// Donne au reste d’Alfred ce que ce domaine sait faire.
pub fn register(ports: &Ports) {
    ports.provide::<dyn Reading>(Arc::new(Reader));
    ports.provide::<dyn Writing>(Arc::new(Writer));
    ports.provide::<dyn Showing>(Arc::new(Viewer));
    ports.join::<dyn LocalEngine>(Arc::new(LocalModels));
}
