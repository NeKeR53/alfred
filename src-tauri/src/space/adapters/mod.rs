//! La technique du domaine `space` : base, disque, réseau, programmes. Aucune décision (`docs/domaines.md`).

pub(in crate::space) mod backups_files;
pub(in crate::space) mod backups_store;
pub(in crate::space) mod docs_store;
pub(in crate::space) mod page_files;
pub(in crate::space) mod reorganize_files;
pub(in crate::space) mod reorganize_store;
pub(in crate::space) mod snapshot_git;
pub(in crate::space) mod space_db_rights;
pub(in crate::space) mod space_db_store;
pub(in crate::space) mod spaces_disk;
pub(in crate::space) mod store;
pub(in crate::space) mod themes_store;
