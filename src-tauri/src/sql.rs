//! Ce que plusieurs lecteurs de bases SQLite écrivent pareil.

use base64::Engine as _;
use rusqlite::types::ValueRef;
use serde_json::{json, Value};

/// Un nom de table ou de colonne, entre guillemets.
pub fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// Un texte, entre apostrophes.
pub fn literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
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
