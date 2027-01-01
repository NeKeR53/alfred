//! Ce qu’une famille d’outils reçoit et rend : l’appel, son exécution, la déclaration d’un outil.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde_json::{json, Value};

use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

pub(super) type Shared = Arc<AppState>;

/// Clé du résultat d’un outil qui porte une image : la CLI l’écrit en PNG.
pub(crate) const IMAGE_KEY: &str = "__image";

/// Un appel d’outil, tel que sa famille le reçoit.
#[derive(Clone, Copy)]
pub(super) struct Call<'a> {
    pub(super) state: &'a Shared,
    pub(super) space: &'a crate::space::Space,
    pub(super) conversation: &'a str,
    pub(super) name: &'a str,
    pub(super) args: &'a Value,
    /// Le chemin commun d’un outil, pour celui qui en enchaîne d’autres (`verify`).
    pub(super) again: Again,
}

/// L’exécution d’un outil, prête mais pas lancée.
pub(super) type Run<'a> = Pin<Box<dyn Future<Output = AppResult<Value>> + Send + 'a>>;

/// Lance un autre outil pour la conversation : état, conversation, nom, arguments.
pub(super) type Again = for<'a> fn(&'a Shared, &'a str, &'a str, &'a Value) -> Run<'a>;

pub(super) fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": { "type": "object", "properties": properties, "required": required, "additionalProperties": false },
    })
}

/// Résultat d’une commande déléguée à un autre domaine ; `None` voudrait dire qu’il ne la connaît plus.
pub(super) fn delegated(result: Option<AppResult<Value>>) -> AppResult<Value> {
    result.unwrap_or_else(|| Err(AppError::new("Commande indisponible dans cette version d’Alfred.")))
}
