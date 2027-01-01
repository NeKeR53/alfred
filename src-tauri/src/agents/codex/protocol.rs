//! Ce qui vaut pour tout échange avec l’`app-server` : son délai, le nom d’Alfred, et la validation des messages.

use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

use crate::kernel::error::{AppError, AppResult};

pub(super) const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
pub(super) const CLIENT: (&str, &str) = ("alfred", "Alfred");

pub(super) fn protocol_error(action: &str) -> AppError {
    AppError::new(format!("Codex CLI n’a pas pu {action}. Fermez la conversation puis réessayez."))
}

/// Valeur typée par le protocole généré : les paramètres envoyés en sont validés.
pub(super) fn typed<T: DeserializeOwned + Serialize>(value: Value) -> AppResult<Value> {
    let typed: T = serde_json::from_value(value).map_err(|error| {
        log::warn!("paramètres Codex refusés par les types du protocole : {error}");
        protocol_error("préparer la requête")
    })?;
    serde_json::to_value(typed).map_err(|_| protocol_error("préparer la requête"))
}

/// Lecture typée d’un message entrant ; `None` si le CLI a dérivé du schéma vendu.
pub(super) fn read<T: DeserializeOwned>(value: &Value) -> Option<T> {
    serde_json::from_value(value.clone()).ok()
}
