//! La technique du domaine `desk` : base, disque, réseau, programmes. Aucune décision (`docs/domaines.md`).

pub(in crate::desk) mod alarms_store;
#[cfg(test)]
pub(in crate::desk) mod fake;
pub(in crate::desk) mod files;
pub(in crate::desk) mod native;
