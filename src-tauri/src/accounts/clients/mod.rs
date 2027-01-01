//! Clients déclarés : les pages et les fonctions de l’espace n’ont pas de réseau. Elles nomment un client, Alfred
//! exécute la requête et y ajoute l’authentification lue dans le coffre. Le fichier d’un client est versionné avec
//! l’espace et ne contient donc aucun secret : seulement l’adresse, la façon de s’authentifier et l’identifiant de
//! l’entrée du coffre à utiliser.

mod account_secret;
mod address;
mod auth;
mod call;
mod catalog;
mod commands;
mod declaration;
mod frame;
mod grant;
mod journal;
mod model;
mod outbound;
mod redactor;
mod request;
mod send;
mod session_login;
mod settings;
mod trial;
mod trust;
#[cfg(test)]
mod tests;

pub(crate) use account_secret::*;
pub(crate) use address::*;
use auth::*;
pub(crate) use call::*;
pub(crate) use catalog::*;
pub(crate) use declaration::*;
pub(crate) use frame::*;
pub(crate) use grant::*;
pub(crate) use journal::*;
pub(crate) use model::*;
pub(crate) use outbound::*;
pub(crate) use redactor::*;
pub(crate) use request::*;
pub(crate) use send::*;
pub(crate) use session_login::*;
pub(crate) use settings::*;
pub(crate) use trial::*;
pub(crate) use trust::*;
pub use commands::handle;
#[cfg(test)]
pub use tests::testing;

#[cfg(test)]
pub(crate) use crate::accounts::api::MASK;
pub use crate::accounts::api::redact;

/// Routes HTTP locales de ce module (retour des connexions SSO).
pub use super::adapters::callback::routes;
