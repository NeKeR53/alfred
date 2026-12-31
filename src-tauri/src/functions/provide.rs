//! Le contrat du domaine (`api`), tenu par son propre code.

use crate::space::api::plugs::{plugs, BrokenIndex, ModuleIndexes, ModulePrograms, ScheduleFollowers};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::http::{HeaderMap, HeaderName, HeaderValue, Method};
use futures_util::future::BoxFuture;
use serde_json::{json, Value};
use tokio::sync::mpsc;

use super::api::*;
use crate::documents::api::TextWaiting;
use crate::memory::api::{MeaningModels, SentFiles};
use crate::accounts::api::{GitJournal, Landing, ModuleFile, ModuleFiles, Outgoing as PageOutgoing, PageFeeds};
use crate::ai::api::{Capability, LocalEngine};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::ports::Ports;
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use crate::{
    functions::channels, functions::file_text, functions::function_results, functions::jobs, functions::module_cli, functions::module_files, functions::module_search,
    functions::module_semantic, functions::semantic_models, functions::python, functions::scripts, functions::states, functions::webhooks,
};

impl GitJournal for HeldFunctions {
    fn record(&self, state: &AppState, reference: &str, ok: bool, duration_ms: Option<u64>, summary: &str, detail: Option<&serde_json::Value>) {
        Functions::record(self, state, Line { kind: "git", subject: reference, ok, duration_ms, summary, detail })
    }
}

impl PageFeeds for HeldLive {
    fn client_changed(&self, state: &AppState, space: &Space, module: &str, reference: &str, client: &str, instance: &str) {
        Live::client_changed(self, state, space, module, reference, client, instance)
    }

    fn forget_client(&self, state: &AppState, space: &Space, client: &str, instance: Option<&str>) {
        Live::forget_client(self, state, space, client, instance)
    }

    fn channel_command<'a>(&'a self, state: &'a std::sync::Arc<AppState>, command: &'a str, args: &'a serde_json::Value) -> futures_util::future::BoxFuture<'a, Option<AppResult<serde_json::Value>>> {
        Live::channels(self, state, command, args)
    }

    fn open_channel(&self, space: &str, module: &str, client: &str, kind: &'static str, outgoing: Option<tokio::sync::mpsc::Sender<PageOutgoing>>) -> AppResult<String> {
        Live::open_channel(self, space, module, client, kind, outgoing)
    }

    fn attach_channel(&self, id: &str, task: tokio::task::AbortHandle) {
        Live::attach_channel(self, id, task)
    }

    fn push(&self, id: &str, event: serde_json::Value) -> bool {
        Live::push(self, id, event)
    }

    fn finish(&self, id: &str, reason: &str, error: bool) {
        Live::finish(self, id, reason, error)
    }
}

impl ModuleFiles for HeldData {
    fn file(&self, space: &Space, module: &str, id: &str) -> AppResult<ModuleFile> {
        ModuleData::file(self, space, module, id).map(|info| ModuleFile { name: info.name, mime: info.mime, size: info.size })
    }

    fn file_path(&self, space: &Space, module: &str, id: &str) -> AppResult<std::path::PathBuf> {
        ModuleData::file_path(self, space, module, id)
    }

    fn receive(&self, space: &Space, module: &str, name: &str, mime: Option<&str>) -> AppResult<Landing> {
        let incoming = ModuleData::receive(self, space, module, name, mime)?;
        let finish = incoming.finish;
        Ok(Landing { path: incoming.path, finish: Box::new(move |size, digest| Ok(serde_json::to_value(finish(size, digest)?)?)) })
    }
}

struct PendingText;

impl TextWaiting for PendingText {
    fn reader_ready(&self) {
        file_text::kick();
    }
}

/// Donne au reste d’Alfred ce que ce domaine sait faire.
pub fn register(ports: &Ports) {
    ports.provide::<dyn TextWaiting>(Arc::new(PendingText));
    ports.provide::<dyn Functions>(Arc::new(HeldFunctions));
    ports.provide::<dyn Programs>(Arc::new(HeldPrograms));
    plugs().provide::<dyn ModulePrograms>(Arc::new(HeldPrograms));
    plugs().provide::<dyn Programs>(Arc::new(HeldPrograms));
    ports.provide::<dyn Live>(Arc::new(HeldLive));
    ports.provide::<dyn ModuleData>(Arc::new(HeldData));
    plugs().provide::<dyn ModuleIndexes>(Arc::new(HeldData));
    ports.provide::<dyn ScheduleFollowers>(Arc::new(HeldFunctions));
    ports.provide::<dyn Embeddings>(Arc::new(HeldEmbeddings));
    ports.provide::<dyn GitJournal>(Arc::new(HeldFunctions));
    ports.provide::<dyn PageFeeds>(Arc::new(HeldLive));
    ports.provide::<dyn ModuleFiles>(Arc::new(HeldData));
    ports.join::<dyn LocalEngine>(Arc::new(HeldEmbeddings));
    ports.provide::<dyn MeaningModels>(Arc::new(HeldEmbeddings));
    ports.provide::<dyn SentFiles>(Arc::new(HeldData));
}

impl MeaningModels for HeldEmbeddings {
    fn embedder(&self, state: &AppState) -> AppResult<Option<Arc<dyn Embedder>>> {
        Embeddings::embedder(self, state)
    }

    fn local(&self, state: &AppState) -> AppResult<Option<Arc<dyn Embedder>>> {
        Embeddings::local(self, state)
    }
}

impl SentFiles for HeldData {
    fn read(&self, space: &Space, module: &str, id: &str) -> AppResult<(String, Vec<u8>)> {
        ModuleData::read(self, space, module, id).map(|(info, bytes)| (info.name, bytes))
    }
}

struct HeldFunctions;
struct HeldPrograms;
struct HeldLive;
struct HeldData;
struct HeldEmbeddings;

fn header_map(headers: &Headers) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (name, value) in headers {
        if let (Ok(name), Ok(value)) = (HeaderName::from_bytes(name.as_bytes()), HeaderValue::from_bytes(value)) {
            map.append(name, value);
        }
    }
    map
}

impl Functions for HeldFunctions {
    fn call<'a>(&'a self, state: &'a Arc<AppState>, reference: &'a str, input: Value, caller: &'a str, examples: bool) -> BoxFuture<'a, AppResult<Value>> {
        Box::pin(super::call_in(state, reference, input, caller, examples))
    }

    fn declare<'a>(&'a self, state: &'a Arc<AppState>, args: Value) -> BoxFuture<'a, AppResult<Value>> {
        Box::pin(async move {
            super::handle(state, "functions.declare", &args).await.unwrap_or_else(|| Err(AppError::new("Déclaration de fonction indisponible.")))
        })
    }

    fn schedules_renamed(&self, state: &AppState, space: &Space, renames: &[(String, String)]) -> AppResult<()> {
        super::adapters::schedules_store::rename(state, &space.key(), renames)
    }

    fn remove<'a>(&'a self, state: &'a Arc<AppState>, reference: &'a str) -> BoxFuture<'a, AppResult<()>> {
        Box::pin(async move {
            super::handle(state, "functions.remove", &json!({ "reference": reference }))
                .await
                .unwrap_or_else(|| Err(AppError::new("Suppression impossible.")))
                .map(drop)
        })
    }

    fn record(&self, state: &AppState, line: Line<'_>) {
        super::journal(state, line.kind, line.subject, line.ok, line.duration_ms, line.summary, line.detail);
    }

    fn hold(&self, modules: &[String]) -> Held {
        Box::new(jobs::hold(modules))
    }

    fn stop(&self, modules: &[String], dirs: &[PathBuf], reason: &str) {
        for dir in dirs {
            crate::functions::adapters::script_process::stop_under(dir, Duration::from_secs(5));
            python::kernel::kernels().stop_under(dir, reason);
        }
        jobs::wait_idle(modules, Duration::from_secs(10));
    }

    fn proven(&self, secret: &str, headers: &Headers, query: &[(String, String)], body: &[u8]) -> bool {
        webhooks::verified(secret, &header_map(headers), query, body)
    }

    fn incoming_input(&self, method: &str, headers: &Headers, query: &[(String, String)], body: &[u8]) -> Value {
        webhooks::input_of(&Method::from_bytes(method.as_bytes()).unwrap_or_default(), &header_map(headers), query, body)
    }
}

impl Programs for HeldPrograms {
    fn interpreter(&self, runtime: Runtime) -> Option<Interpreter> {
        scripts::interpreter(runtime)
    }

    fn missing(&self, runtime: Runtime) -> Option<String> {
        scripts::availability(runtime)
    }

    fn python_problems(&self, requirements: &[String], version: Option<&str>, unknown: &[String]) -> Vec<String> {
        python::env::declared_problems(requirements, version, unknown)
    }

    fn agent_commands(&self, state: &AppState, space: &Space, module: &str) -> Vec<String> {
        space.module(module).map(|manifest| module_cli::agent_commands(state, space, &manifest)).unwrap_or_default()
    }

    fn cli_problems(&self, owner: &str, name: &str, decl: &crate::space::api::CliDecl, needs: &[crate::kernel::space::ClientNeed]) -> Vec<String> {
        crate::functions::module_cli::declaration_problems(owner, name, decl, needs)
    }
}

impl ModulePrograms for HeldPrograms {
    fn missing(&self, runtime: Runtime) -> Option<String> {
        Programs::missing(self, runtime)
    }

    fn python_problems(&self, requirements: &[String], version: Option<&str>, unknown: &[String]) -> Vec<String> {
        Programs::python_problems(self, requirements, version, unknown)
    }

    fn cli_problems(&self, owner: &str, name: &str, decl: &crate::space::api::CliDecl, needs: &[crate::kernel::space::ClientNeed]) -> Vec<String> {
        Programs::cli_problems(self, owner, name, decl, needs)
    }
}

impl ModuleIndexes for HeldData {
    fn sync(&self, space: &Space, module: &str) -> Vec<BrokenIndex> {
        ModuleData::sync_indexes(self, space, module).into_iter().map(|problem| BrokenIndex { file: problem.file, message: problem.message }).collect()
    }

    fn forget(&self, space: &Space, module: &str) -> AppResult<()> {
        ModuleData::forget_indexes(self, space, module)
    }
}

impl ScheduleFollowers for HeldFunctions {
    fn schedules_renamed(&self, state: &AppState, space: &Space, renames: &[(String, String)]) -> AppResult<()> {
        Functions::schedules_renamed(self, state, space, renames)
    }
}

impl Live for HeldLive {
    fn state<'a>(&'a self, state: &'a Arc<AppState>, args: &'a Value) -> BoxFuture<'a, Option<AppResult<Value>>> {
        Box::pin(states::handle(state, "frame.states.get", args))
    }

    fn overview(&self, space: &Space) -> Value {
        states::agent_overview(space)
    }

    fn forget_module(&self, state: &AppState, space: &Space, module: &str) {
        states::forget_module(state, space, module);
    }

    fn forget_client(&self, state: &AppState, space: &Space, client: &str, instance: Option<&str>) {
        states::forget_client(state, space, client, instance);
    }

    fn client_changed(&self, state: &AppState, space: &Space, module: &str, reference: &str, client: &str, instance: &str) {
        function_results::written(state, space, module, reference, client, instance);
    }

    fn open_channel(&self, space: &str, module: &str, client: &str, kind: &'static str, outgoing: Option<mpsc::Sender<Outgoing>>) -> AppResult<String> {
        channels::open(space, module, client, kind, outgoing)
    }

    fn attach_channel(&self, id: &str, task: tokio::task::AbortHandle) {
        channels::attach(id, task);
    }

    fn push(&self, id: &str, event: Value) -> bool {
        channels::push(id, event)
    }

    fn finish(&self, id: &str, reason: &str, error: bool) {
        channels::finish(id, reason, error);
    }

    fn channels<'a>(&'a self, state: &'a Arc<AppState>, command: &'a str, args: &'a Value) -> BoxFuture<'a, Option<AppResult<Value>>> {
        Box::pin(channels::handle(state, command, args))
    }
}

impl ModuleData for HeldData {
    fn file(&self, space: &Space, module: &str, id: &str) -> AppResult<FileInfo> {
        module_files::info(space, module, id)
    }

    fn file_path(&self, space: &Space, module: &str, id: &str) -> AppResult<PathBuf> {
        module_files::path_of(space, module, id)
    }

    fn read(&self, space: &Space, module: &str, id: &str) -> AppResult<(FileInfo, Vec<u8>)> {
        module_files::read(space, module, id)
    }

    fn save(&self, space: &Space, module: &str, name: &str, mime: Option<&str>, bytes: &[u8]) -> AppResult<FileInfo> {
        module_files::save(space, module, name, mime, bytes)
    }

    fn receive(&self, space: &Space, module: &str, name: &str, mime: Option<&str>) -> AppResult<IncomingFile> {
        let incoming = module_files::begin(space, module, name, mime)?;
        Ok(IncomingFile { path: incoming.path.clone(), finish: Box::new(move |size, sha256| incoming.finish(size, sha256)) })
    }

    fn sync_indexes(&self, space: &Space, module: &str) -> Vec<IndexProblem> {
        module_search::sync_indexes(space, module)
    }

    fn forget_indexes(&self, space: &Space, module: &str) -> AppResult<()> {
        module_search::forget_indexes(space, module)
    }

    fn search(&self, space: &Space, module: &str, index: &str, text: &str, limit: usize) -> AppResult<Value> {
        module_search::query(space, module, &module_search::Query { index, text, limit, offset: 0, raw: false, prefix: true })
    }

    fn search_by_meaning(&self, space: &Space, module: &str, index: &str, text: &str, limit: usize, model: &dyn Embedder) -> AppResult<Value> {
        module_semantic::search(space, module, index, text, limit, model)
    }
}

impl Embeddings for HeldEmbeddings {
    fn embedder(&self, state: &AppState) -> AppResult<Option<Arc<dyn Embedder>>> {
        semantic_models::embedder(state)
    }

    fn local(&self, state: &AppState) -> AppResult<Option<Arc<dyn Embedder>>> {
        semantic_models::local_embedder(state)
    }

    fn missing_model(&self) -> AppError {
        module_semantic::missing_model()
    }

    fn excluded(&self, state: &AppState) -> AppResult<BTreeSet<String>> {
        module_semantic::excluded(state)
    }


    fn warm(&self, state: &Arc<AppState>) {
        semantic_models::warm(state);
    }
}

impl LocalEngine for HeldEmbeddings {
    fn capabilities(&self) -> &'static [Capability] {
        &[Capability::Embeddings]
    }
    fn ready(&self, state: &AppState, _capability: Capability) -> bool {
        semantic_models::serving(state)
    }
    fn status(&self, state: &AppState, _capability: Capability) -> Option<Value> {
        Some(semantic_models::model_status(state))
    }
    fn offer<'a>(&'a self, state: &'a Arc<AppState>, _capability: Capability) -> BoxFuture<'a, AppResult<Value>> {
        let state = state.clone();
        Box::pin(async move { tokio::task::spawn_blocking(move || semantic_models::model_status(&state)).await.map_err(|_| AppError::new("L’état du modèle n’a pas pu être lu.")) })
    }
    fn download<'a>(&'a self, state: &'a Arc<AppState>, _capability: Capability, _model: &'a str) -> BoxFuture<'a, Option<AppResult<Value>>> {
        Box::pin(async move { module_semantic::handle(state, "semantic.download", &Value::Null).await })
    }
    fn remove<'a>(&'a self, state: &'a Arc<AppState>, _capability: Capability, model: &'a str) -> BoxFuture<'a, Option<AppResult<Value>>> {
        let (state, model) = (state.clone(), model.to_string());
        Box::pin(async move { Some(crate::kernel::blocking::blocking(move || semantic_models::remove_former(&state, &model).map(|()| Value::Null)).await) })
    }
    fn provider_changed<'a>(&'a self, _state: &'a Arc<AppState>, _capability: Capability) -> BoxFuture<'a, ()> {
        Box::pin(async { module_semantic::provider_changed() })
    }
    fn secrets_changed(&self) {
        module_semantic::provider_changed()
    }
}
