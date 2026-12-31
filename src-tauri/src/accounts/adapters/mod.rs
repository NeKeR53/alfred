//! La technique du domaine `accounts` : base, disque, réseau, programmes. Aucune décision (`docs/domaines.md`).

pub(in crate::accounts) mod client_files;
pub(in crate::accounts) mod clients_store;
pub(crate) mod http;
pub(in crate::accounts) mod vault_store;
