//! Le contrat du domaine (`api`), tenu par son propre code.

use crate::space::api::plugs::{plugs, ModuleModels};
use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde_json::Value;

use crate::accounts::api::ModuleEngines;
use crate::ai::api::*;
use crate::kernel::error::{AppError, AppResult};
use crate::ai::learned::{actions, adresse, gestes, journal, model, pastille};
use crate::kernel::ports::Ports;
use crate::space::api::ModuleManifest;
use crate::kernel::state::AppState;
use crate::{ai::ai_local, ai::ai_providers, ai::ai_secret, ai::decisions, ai::learned, ai::model_files};

struct Providers;

impl Engines for Providers {
    fn resolve<'a>(&'a self, state: &'a Arc<AppState>, capability: Capability) -> BoxFuture<'a, AppResult<Provider>> {
        Box::pin(ai_providers::resolve(state, capability))
    }
    fn resolve_blocking(&self, state: &AppState, capability: Capability) -> AppResult<Provider> {
        ai_providers::resolve_blocking(state, capability)
    }
    fn resolve_for_module<'a>(&'a self, state: &'a Arc<AppState>, capability: Capability, module: &'a str) -> BoxFuture<'a, AppResult<Provider>> {
        Box::pin(ai_providers::resolve_for_module(state, capability, module))
    }
    fn resolve_for_module_blocking(&self, state: &AppState, module: &str, capability: Capability) -> AppResult<Provider> {
        ai_providers::resolve_for_module_blocking(state, module, capability)
    }
    fn uses_service(&self, state: &AppState, capability: Capability) -> bool {
        ai_providers::uses_service(state, capability)
    }
    fn declares(&self, state: &AppState, module: &str, capability: Capability) -> bool {
        ai_providers::declares(state, module, capability)
    }
    fn module_steps(&self, state: &AppState, manifest: &ModuleManifest) -> Vec<Value> {
        ai_providers::module_steps(state, manifest)
    }
    fn module_warnings(&self, manifest: &ModuleManifest) -> Vec<String> {
        ai_providers::module_warnings(manifest)
    }
    fn manifest_problems(&self, manifest: &ModuleManifest) -> Vec<String> {
        ai_providers::manifest_problems(manifest)
    }
    fn memory_model(&self, state: &AppState) -> AppResult<Value> {
        ai_providers::memory_model(state)
    }
    fn set_memory_model(&self, state: &AppState, args: &Value) -> AppResult<Value> {
        ai_providers::set_memory_model(state, args)
    }
    fn memory_writer(&self, state: &AppState) -> AppResult<Option<RemoteProvider>> {
        ai_providers::memory_writer(state)
    }
}

impl ModuleModels for Providers {
    fn manifest_problems(&self, manifest: &ModuleManifest) -> Vec<String> {
        Engines::manifest_problems(self, manifest)
    }
}

struct Services;

impl Inference for Services {
    fn embed_blocking(&self, remote: &RemoteProvider, texts: &[String]) -> AppResult<Vec<Vec<f32>>> {
        ai_providers::block_on(ai_providers::embed(remote, texts))
    }
    fn chat_blocking(&self, remote: &RemoteProvider, messages: &[ChatMessage], options: ChatOptions) -> AppResult<String> {
        ai_providers::block_on(ai_providers::chat(remote, messages, options))
    }
    fn transcribe<'a>(&'a self, remote: &'a RemoteProvider, wav: Vec<u8>, language: Option<&'a str>) -> BoxFuture<'a, AppResult<Transcript>> {
        Box::pin(ai_providers::transcribe(remote, wav, language))
    }
    fn diarize<'a>(&'a self, remote: &'a RemoteProvider, wav: Vec<u8>, language: Option<&'a str>) -> BoxFuture<'a, AppResult<Vec<Segment>>> {
        Box::pin(ai_providers::diarize(remote, wav, language))
    }
    fn speak<'a>(&'a self, remote: &'a RemoteProvider, text: &'a str) -> BoxFuture<'a, AppResult<Audio>> {
        Box::pin(ai_providers::speak(remote, text))
    }
}

struct Stamps;

impl Secrecy for Stamps {
    fn module_secret(&self, state: &AppState, module: &str) -> bool {
        ai_secret::module_secret(state, module)
    }
    fn secret_modules(&self, state: &AppState) -> BTreeSet<String> {
        ai_secret::secret_modules(state)
    }
    fn hidden_modules(&self, state: &AppState, conversation: &str) -> BTreeSet<String> {
        ai_secret::hidden_modules(state, conversation)
    }
    fn guard_module(&self, state: &AppState, conversation: &str, module: &str) -> AppResult<()> {
        ai_secret::guard_module(state, conversation, module)
    }
    fn guard_module_for_agent(&self, state: &AppState, agent: &str, module: &str) -> AppResult<()> {
        ai_secret::guard_module_for_agent(state, agent, module)
    }
    fn guard_reference(&self, state: &AppState, conversation: &str, reference: &str) -> AppResult<()> {
        ai_secret::guard_reference(state, conversation, reference)
    }
    fn check_start(&self, state: &AppState, provider: &str, model: Option<&str>, modules: &[String]) -> AppResult<()> {
        ai_secret::check_start(state, provider, model, modules)
    }
    fn conversation_secret(&self, state: &AppState, conversation: &str) -> bool {
        ai_secret::conversation_secret(state, conversation)
    }
    fn harness_secret(&self, state: &AppState, provider: &str, model: Option<&str>) -> bool {
        ai_secret::harness_secret(state, provider, model)
    }
    fn provider_secret(&self, state: &AppState, provider: &Provider) -> bool {
        ai_secret::provider_secret(state, provider)
    }
    fn harness_title(&self, provider: &str, model: Option<&str>) -> String {
        ai_secret::harness_title(provider, model)
    }
}

struct Downloads;

impl LocalModels for Downloads {
    fn wanted(&self, state: &AppState, capability: Capability) -> Option<String> {
        ai_local::read_wanted(state, capability)
    }
    fn want(&self, state: &AppState, capability: Capability, model: Option<&str>) -> AppResult<()> {
        ai_local::write_wanted(state, capability, model)
    }
    fn choose_transcription<'a>(&'a self, state: &'a Arc<AppState>, model: &'a str) -> BoxFuture<'a, AppResult<Value>> {
        Box::pin(ai_local::choose_transcription(state, model))
    }
    fn fetch<'a>(
        &'a self,
        spec: &'a ModelSpec,
        state: &'a AppState,
        total_hint: u64,
        error: &'a (dyn Fn(String) -> AppError + Send + Sync),
        progress: Box<dyn Fn(u64, u64) + Send + Sync>,
    ) -> BoxFuture<'a, AppResult<String>> {
        Box::pin(model_files::fetch(spec, state, total_hint, error, move |received, total| progress(received, total)))
    }
}

struct Laya;

impl Decisions for Laya {
    fn warm_for_module(&self, state: &Arc<AppState>, module_dir: PathBuf) {
        decisions::warm_for_module(state, module_dir)
    }
    fn decide<'a>(&'a self, state: &'a Arc<AppState>, args: &'a Value) -> BoxFuture<'a, AppResult<Value>> {
        Box::pin(async move { decisions::handle(state, "frame.ai.decide", args).await.unwrap_or_else(|| Err(AppError::new("La décision locale est indisponible."))) })
    }
    fn ready(&self, state: &Arc<AppState>) {
        learned::ready(state)
    }
    fn ensure_after_startup(&self, state: &Arc<AppState>) {
        model::ensure_after_startup(state)
    }
    fn learn(&self, state: &AppState, id: &str, text: &str, label: &str, source: Source) -> AppResult<Source> {
        learned::learn(state, id, text, label, source)
    }
    fn action_id(&self, text: &str) -> &'static str {
        actions::id_of(text)
    }
    fn action_situation(&self, tale: Option<&str>, shown: bool, video: Option<bool>, listening: bool, live: bool) -> String {
        actions::situation(tale, shown, video, listening, live)
    }
    fn action_text(&self, said: &str, situation: &str) -> String {
        actions::read_text(said, situation)
    }
    fn action_is_short(&self, text: &str) -> bool {
        actions::is_short(text)
    }
    fn read_action<'a>(&'a self, state: &'a Arc<AppState>, text: &'a str) -> BoxFuture<'a, Option<&'static str>> {
        Box::pin(actions::read(state, text))
    }
    fn desk_phrases(&self) -> &'static [(&'static str, String, String)] {
        actions::desk_phrases()
    }
    fn gesture_ids(&self) -> Vec<&'static str> {
        gestes::ids()
    }
    fn agreements(&self, state: &AppState) -> HashSet<String> {
        gestes::agreements(state)
    }
    fn read_gesture<'a>(&'a self, state: &'a Arc<AppState>, text: &'a str) -> BoxFuture<'a, Option<Gesture>> {
        Box::pin(gestes::read(state, text))
    }
    fn address_text(&self, previous: &[(&str, &str)], mark: &str, phrase: &str) -> String {
        adresse::read_text(previous, mark, phrase)
    }
    fn read_address<'a>(&'a self, state: &'a Arc<AppState>, text: &'a str) -> BoxFuture<'a, Option<Choice>> {
        Box::pin(adresse::read(state, text))
    }
    fn address_action(&self, choice: Option<Choice>, called: Call, speaker: Speaker, following: bool) -> Action {
        adresse::act(choice, called, speaker, following)
    }
}

struct Router;

impl Routing for Router {
    fn route<'a>(&'a self, state: &'a Arc<AppState>, text: &'a str, speaking: Option<Target>) -> BoxFuture<'a, Routed> {
        Box::pin(pastille::route(state, text, speaking))
    }
    fn routed(&self, state: &AppState, text: &str) {
        learned::routed(state, pastille::ID, text)
    }
    fn routed_context(&self, by: By) -> Value {
        pastille::routed_context(by)
    }
    fn routed_to(&self, state: &AppState, agent: &str, request: &str) {
        pastille::routed_to(state, agent, request)
    }
    fn routed_finished(&self, state: &AppState, agent: &str, request: &str) -> bool {
        pastille::routed_finished(state, agent, request)
    }
    fn missing_examples(&self, state: &AppState) -> Vec<(String, String)> {
        pastille::missing_examples(state)
    }
    fn alfred_context(&self, current: Option<&str>, rerouted_from: Option<&str>, missing: &[(String, String)]) -> Option<Value> {
        pastille::alfred_context(current, rerouted_from, missing)
    }
    fn sent_to_alfred(&self, conversation: &str, request: &str, text: &str, started: i64, rerouted: bool) {
        pastille::sent_to_alfred(conversation, request, text, started, rerouted)
    }
    fn alfred_finished(&self, state: &AppState, asked_in: &str, request: &str, used: &str, done: bool) {
        pastille::alfred_finished(state, asked_in, request, used, done)
    }
    fn entrusted(&self, state: &AppState, coordinator: &str, agent: &str, request: Option<&str>, mission: Option<&str>) -> bool {
        pastille::entrusted(state, coordinator, agent, request, mission)
    }
    fn asked_for(&self, mission: &str) -> Option<String> {
        pastille::asked_for(mission)
    }
    fn journal_add(&self, state: &AppState, entry: Entry) {
        journal::add(state, entry)
    }
    fn journal_refused(&self, state: &AppState, request: &str) {
        journal::refused(state, request)
    }
    fn journal_in_turn(&self, state: &AppState, request: &str, turn: &str) {
        journal::in_turn(state, request, turn)
    }
    fn journal_in_trace(&self, state: &AppState, request: &str, trace: &str) {
        journal::in_trace(state, request, trace)
    }
}

impl ModuleEngines for Providers {
    fn setup_steps(&self, state: &AppState, manifest: &crate::space::api::ModuleManifest) -> Vec<serde_json::Value> {
        Engines::module_steps(self, state, manifest)
    }

    fn setup_warnings(&self, manifest: &crate::space::api::ModuleManifest) -> Vec<String> {
        Engines::module_warnings(self, manifest)
    }
}

/// Donne au reste d’Alfred ce que ce domaine sait faire.
pub fn register(ports: &Ports) {
    ports.provide::<dyn Engines>(Arc::new(Providers));
    plugs().provide::<dyn ModuleModels>(Arc::new(Providers));
    ports.provide::<dyn Inference>(Arc::new(Services));
    ports.provide::<dyn Secrecy>(Arc::new(Stamps));
    ports.provide::<dyn LocalModels>(Arc::new(Downloads));
    ports.provide::<dyn Decisions>(Arc::new(Laya));
    ports.provide::<dyn Routing>(Arc::new(Router));
    ports.provide::<dyn ModuleEngines>(Arc::new(Providers));
}
