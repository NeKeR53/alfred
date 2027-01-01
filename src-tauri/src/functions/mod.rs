//! Fonctions de l’espace : des modules partagés, déclarés dans le manifeste de leur module, que les pages, les
//! agents, les webhooks et la planification appellent de la même façon. Elles s’exécutent dans un cadre invisible de
//! la coquille, avec le même pont que les pages : Rust transmet l’appel et attend le résultat.

mod adapters;
pub(crate) mod channels;
pub(crate) mod commands;
mod event_publishing;
pub(crate) mod file_text;
mod function_call;
mod function_commands;
pub(crate) mod function_results;
mod function_run;
pub(crate) mod jobs;
pub(crate) mod module_cli;
pub(crate) mod module_documents;
pub(crate) mod module_events;
pub(crate) mod module_files;
pub(crate) mod module_history;
pub(crate) mod module_search;
pub(crate) mod module_semantic;
pub(crate) mod python;
mod refresh_registry;
mod run_journal;
pub(crate) mod schedules;
pub(crate) mod script_sdk;
pub(crate) mod scripts;
mod sdk_grants;
mod sdk_messages;
pub(crate) mod semantic_models;
mod semantic_wake;
mod state_age;
mod state_feeding;
pub(crate) mod state_refresh;
mod state_store;
pub(crate) mod state_targets;
mod state_writing;
pub(crate) mod states;
pub(crate) mod states_disk;
pub(crate) mod team_sync;
pub(crate) mod webhooks;

pub mod api;
pub mod provide;

pub use function_call::{call, call_in};
pub use function_commands::{draft_needs_write, handle};
pub use run_journal::{journal, without_success};
