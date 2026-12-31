//! La technique du domaine `functions` : base, disque, réseau, programmes. Aucune décision (`docs/domaines.md`).

pub(in crate::functions) mod embed_engines;
pub(in crate::functions) mod file_text_store;
pub(in crate::functions) mod function_sources;
pub(in crate::functions) mod history_store;
pub(in crate::functions) mod host;
pub(in crate::functions) mod http;
pub(in crate::functions) mod jobs_store;
pub(in crate::functions) mod module_events_store;
pub(in crate::functions) mod module_file_store;
pub(in crate::functions) mod module_semantic_store;
pub(in crate::functions) mod options_file;
pub(in crate::functions) mod python_env_files;
pub(in crate::functions) mod python_process;
pub(in crate::functions) mod python_sdk;
pub(in crate::functions) mod schedules_store;
pub(in crate::functions) mod script_process;
pub(in crate::functions) mod search_store;
pub(in crate::functions) mod states_store;
pub(in crate::functions) mod team_repository;
pub(in crate::functions) mod team_sync_store;
pub(in crate::functions) mod webhooks_store;
