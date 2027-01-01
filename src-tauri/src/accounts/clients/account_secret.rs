//! Le secret d’un compte, lu au coffre. Les erreurs disent quoi faire, jamais ce que vaut le secret.

use std::sync::Arc;

use serde_json::Value;

use super::Client;
use crate::accounts::api::ReservedKeys;
use crate::accounts::vault;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

/// Entrée du coffre d’un client et ses champs secrets. Les erreurs disent quoi faire, jamais ce que vaut le secret.
pub async fn secret_of(state: &Arc<AppState>, client: &Client) -> AppResult<(vault::Entry, Option<Value>)> {
    let id = client.auth.secret.as_deref().ok_or_else(|| {
        AppError::new(format!(
            "Le service « {} » n’a pas de mot de passe ou de clé. Le choisir dans Réglages › Comptes.",
            client.label
        ))
    })?;
    let entry = vault::entry(state, id)?.ok_or_else(|| {
        AppError::new(format!(
            "Le client « {} » attend l’entrée « {id} » du coffre, qui n’existe pas sur ce poste. La créer dans Réglages › Comptes.",
            client.label
        ))
    })?;
    if Some(entry.kind.as_str()) != client.auth.kind.vault_kind() {
        return Err(AppError::new(format!(
            "L’entrée « {} » du coffre n’est pas du type attendu par le client « {} ».",
            entry.label, client.label
        )));
    }
    state.port::<dyn ReservedKeys>().refuse_account(state, id)?;
    let secret = vault::read_secret_async(id).await?;
    Ok((entry, secret))
}

pub(super) fn missing_secret(client: &Client) -> AppError {
    AppError::new(format!(
        "Le mot de passe ou la clé du service « {} » n’est pas renseigné. Le saisir dans Réglages › Comptes.",
        client.label
    ))
}
