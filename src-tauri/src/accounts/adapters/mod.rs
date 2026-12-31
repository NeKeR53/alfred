//! La technique du domaine `accounts` : base, disque, réseau, programmes. Aucune décision (`docs/domaines.md`).

pub(in crate::accounts) mod client_cache_store;
pub(in crate::accounts) mod client_files;
pub(in crate::accounts) mod clients_store;
pub(crate) mod http;
pub(in crate::accounts) mod disk;
pub(in crate::accounts) mod openers;
pub(in crate::accounts) mod repository;
pub(in crate::accounts) mod downloads;
pub(in crate::accounts) mod sockets;
pub(in crate::accounts) mod vault_store;
pub(crate) mod callback;
pub(in crate::accounts) mod keychain;
pub(in crate::accounts) mod websocket;
