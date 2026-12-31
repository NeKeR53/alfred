//! La technique du domaine `skills` : base, disque, réseau, programmes. Aucune décision (`docs/domaines.md`).

pub(in crate::skills) mod grant_store;
pub(in crate::skills) mod kept_store;
pub(in crate::skills) mod key_store;
pub(in crate::skills) mod apm_files;
pub(in crate::skills) mod apm_hosts;
pub(in crate::skills) mod apm_process;
pub(in crate::skills) mod apm_receipts;
pub(in crate::skills) mod command_run;
pub(in crate::skills) mod programs;
pub(in crate::skills) mod script_files;
pub(in crate::skills) mod skill_dirs;
pub(in crate::skills) mod tree;
