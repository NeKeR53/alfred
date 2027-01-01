//! Joindre un service : clients, connexions, coffre, accords, dossiers du poste.

mod adapters;
pub(crate) mod cli_account;
pub(crate) mod client_cache;
pub(crate) mod client_reads;
pub(crate) mod clients;
pub(crate) mod folder_git;
pub(crate) mod folders;
pub(crate) mod oauth;
mod oauth_return;
pub(crate) mod permissions;
pub(crate) mod secret_refs;
pub(crate) mod sessions;
pub(crate) mod setup;
pub(crate) mod tool_accounts;
pub(crate) mod transport;
pub(crate) mod vault;

pub mod api;
pub mod provide;
