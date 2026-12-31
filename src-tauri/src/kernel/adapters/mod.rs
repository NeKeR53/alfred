//! La technique du noyau : base du poste, fichiers, système. Aucune décision (`docs/domaines.md`).
//! `atomic`, `best_effort` et `kept_json` servent aux adaptateurs de tous les domaines.

pub(in crate::kernel) mod app_runtime;
pub(crate) mod atomic;
pub(in crate::kernel) mod awake;
pub(crate) mod base;
pub(crate) mod best_effort;
pub(in crate::kernel) mod database_stamp;
pub(in crate::kernel) mod folders;
pub(in crate::kernel) mod grants_db;
pub(in crate::kernel) mod journal_db;
pub(crate) mod kept_json;
pub(in crate::kernel) mod scopes_db;
pub(in crate::kernel) mod settings_db;
pub(in crate::kernel) mod space_database;
pub(in crate::kernel) mod space_disk;
pub(in crate::kernel) mod user_env;
