//! La technique du domaine `functions` : base, disque, réseau, programmes. Aucune décision (`docs/domaines.md`).

pub(in crate::functions) mod file_text_store;
pub(in crate::functions) mod host;
pub(in crate::functions) mod jobs_store;
pub(in crate::functions) mod module_events_store;
pub(in crate::functions) mod module_semantic_store;
pub(in crate::functions) mod schedules_store;
pub(in crate::functions) mod script_process;
pub(in crate::functions) mod team_sync_store;
pub(in crate::functions) mod webhooks_store;
