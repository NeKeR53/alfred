//! La technique du domaine `automations` : base, disque, réseau, programmes. Aucune décision (`docs/domaines.md`).

pub(in crate::automations) mod files;
pub(in crate::automations) mod http;
pub(in crate::automations) mod store;
pub(in crate::automations) mod supervision_store;
pub(in crate::automations) mod timed_store;
