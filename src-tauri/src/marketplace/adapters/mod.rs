//! La technique du domaine `marketplace` : git et disque. Aucune décision (`docs/domaines.md`).

pub(in crate::marketplace) mod auto_store;
pub(in crate::marketplace) mod clones;
pub(in crate::marketplace) mod folders;
pub(in crate::marketplace) mod lock_store;
pub(in crate::marketplace) mod module_files;
pub(in crate::marketplace) mod policy_store;
pub(in crate::marketplace) mod previous_store;
