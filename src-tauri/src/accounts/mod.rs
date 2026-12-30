//! Joindre un service : clients, connexions, coffre, accords, dossiers du poste.

pub(crate) mod cli_account;
pub(crate) mod client_cache;
pub(crate) mod client_reads;
pub(crate) mod clients;
mod clients_store;
pub(crate) mod folder_git;
pub(crate) mod folders;
pub(crate) mod oauth;
pub(crate) mod permissions;
pub(crate) mod secret_refs;
pub(crate) mod sessions;
pub(crate) mod setup;
pub(crate) mod tool_accounts;
pub(crate) mod transport;
pub(crate) mod vault;
mod vault_store;

pub mod api;
pub mod provide;
