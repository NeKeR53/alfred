//! Ce que SQLite montre au reste d’Alfred : une base ouverte, son erreur, l’auteur de ses écritures, ses valeurs.

use base64::Engine as _;
use rusqlite::types::ValueRef;
use serde_json::{json, Value};

use crate::kernel::error::{AppError, AppResult};

/// Une base ouverte. Le métier la passe à ses adaptateurs, qui seuls l’interrogent.
pub type Base = rusqlite::Connection;

impl From<rusqlite::Error> for AppError {
    fn from(error: rusqlite::Error) -> Self {
        Self::new(crate::kernel::i18n::fr(format!("Base de données : {error}")))
    }
}

/// Fixe l’auteur rendu par `alfred_actor()` sur cette connexion.
pub(in crate::kernel) fn set_actor(db: &Base, actor: &str) -> AppResult<()> {
    use rusqlite::functions::FunctionFlags;
    let actor = actor.to_string();
    db.create_scalar_function("alfred_actor", 0, FunctionFlags::SQLITE_UTF8, move |_| Ok(actor.clone()))?;
    Ok(())
}

/// Une valeur en JSON, sans perte : un BLOB devient `{ "$blob": "<base64>" }`.
pub fn to_json(value: ValueRef<'_>) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(number) => json!(number),
        ValueRef::Real(number) => json!(number),
        ValueRef::Text(text) => Value::String(String::from_utf8_lossy(text).to_string()),
        ValueRef::Blob(bytes) => json!({ "$blob": base64::engine::general_purpose::STANDARD.encode(bytes) }),
    }
}
