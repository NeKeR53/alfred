//! Clients déclarés : les pages et les fonctions de l’espace n’ont pas de réseau. Elles nomment un client, Alfred
//! exécute la requête et y ajoute l’authentification lue dans le coffre. Le fichier d’un client est versionné avec
//! l’espace et ne contient donc aucun secret : seulement l’adresse, la façon de s’authentifier et l’identifiant de
//! l’entrée du coffre à utiliser.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::http::header::{AUTHORIZATION, CONTENT_LENGTH, CONTENT_TYPE, LOCATION, SET_COOKIE};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use url::Url;

use super::adapters::client_files;
use super::adapters::clients_store as store;
use super::adapters::http::{self as adapter, BodyError, Failure, Http, Reply};
use crate::accounts::api::{ExampleData, ModuleFiles, PageFeeds, ReservedKeys};
use crate::accounts::permissions::{self, Subject};
use crate::accounts::{oauth, vault};
use crate::kernel::app_db::{self, JournalEntry};
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::space::{slug, valid_id, Space};
use crate::kernel::state::AppState;

mod address;
mod auth;
mod catalog;
mod declaration;
mod frame;
mod model;
mod request;
mod send;
mod settings;
mod trial;
mod trust;
#[cfg(test)]
mod tests;

pub(crate) use address::*;
pub(crate) use auth::*;
pub(crate) use catalog::*;
pub(crate) use declaration::*;
pub(crate) use frame::*;
pub(crate) use model::*;
pub(crate) use request::*;
pub(crate) use send::*;
pub(crate) use settings::*;
pub(crate) use trial::*;
pub(crate) use trust::*;
#[cfg(test)]
pub use tests::testing;

pub(crate) use crate::accounts::api::{written_forms, MASK};
pub use crate::accounts::api::redact;

/// Traite les commandes de ce module ; `None` quand la commande ne le concerne pas.
pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    // Canaux ouverts par `client(id).stream` ou `client(id).socket` (`channels.rs`).
    if command.starts_with("frame.channels.") {
        return state.port::<dyn PageFeeds>().channel_command(state, command, args).await;
    }
    let result = match command {
        "frame.clients.request" => frame_request(state, args).await,
        "frame.clients.download" => crate::accounts::transport::download(state, args).await,
        "frame.clients.stream" => crate::accounts::transport::stream(state, args).await,
        "frame.clients.socket" => crate::accounts::transport::socket(state, args).await,
        "frame.clients.clearCache" => frame_clear_cache(state, args),
        "frame.clients.instances" => frame_instances(state, args),
        "frame.clients.params" => frame_params(state, args),
        "clients.test" => test_client(state, args).await,
        "clients.probe" => probe(args).await,
        "clients.connect" => match state.space().and_then(|space| require_instance(&space, args)) {
            Ok(client) => oauth::begin(state, &client).await.map(|url| json!({ "authorizationUrl": url })),
            Err(error) => Err(error),
        },
        "clients.disconnect" => match state.space().and_then(|space| require_instance(&space, args)) {
            Ok(client) => oauth::disconnect(state, &client).await,
            Err(error) => Err(error),
        },
        "clients.list" | "clients.save" | "clients.declare" | "clients.validate" | "clients.delete"
        | "clients.bind" | "clients.saveInstance" | "clients.deleteInstance" | "clients.defaultInstance" => {
            // Lecture du trousseau et git : hors des fils asynchrones.
            let (state, command, args) = (state.clone(), command.to_string(), args.clone());
            vault::blocking(move || match command.as_str() {
                "clients.list" => list(&state),
                "clients.save" => write_client(&state, &args, true),
                "clients.declare" => write_client(&state, &args, false),
                "clients.validate" => validate_client(&state, &args),
                "clients.delete" => delete(&state, &args),
                "clients.saveInstance" => save_instance(&state, &args),
                "clients.deleteInstance" => delete_instance(&state, &args),
                "clients.defaultInstance" => default_instance(&state, &args),
                _ => bind(&state, &args),
            })
            .await
        }
        _ => return None,
    };
    Some(result)
}

/// Routes HTTP locales de ce module (retour des connexions SSO).
pub fn routes() -> axum::Router<Arc<AppState>> {
    axum::Router::new().route("/oauth/callback", axum::routing::get(oauth::callback))
}
