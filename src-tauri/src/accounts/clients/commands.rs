//! Les commandes des comptes : chacune part vers le fichier qui la traite.

use std::sync::Arc;

use serde_json::{json, Value};

use super::{
    bind, default_instance, delete, delete_instance, frame_clear_cache, frame_instances, frame_params, frame_request,
    list, probe, require_instance, save_instance, test_client, validate_client, write_client, AuthKind,
};
use crate::accounts::api::PageFeeds;
use crate::accounts::{oauth, sessions, transport, vault};
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

/// Traite les commandes de ce module ; `None` quand la commande ne le concerne pas.
pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    // Canaux ouverts par `client(id).stream` ou `client(id).socket` (`channels.rs`).
    if command.starts_with("frame.channels.") {
        return state.port::<dyn PageFeeds>().channel_command(state, command, args).await;
    }
    let result = match command {
        "frame.clients.request" => frame_request(state, args).await,
        "frame.clients.download" => transport::download(state, args).await,
        "frame.clients.stream" => transport::stream(state, args).await,
        "frame.clients.socket" => transport::socket(state, args).await,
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
            Ok(client) if client.auth.kind == AuthKind::Session => sessions::forget(state, &client).await,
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
