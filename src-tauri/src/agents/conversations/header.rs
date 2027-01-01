//! L’en-tête d’une conversation.

use serde_json::Value;

/// En-tête d’une conversation : elle sans ses tours, ce que la liste montre.
pub(super) fn header_of(conversation: &Value) -> String {
    match conversation.as_object() {
        Some(fields) => Value::Object(
            fields.iter().filter(|(key, _)| key.as_str() != "turns").map(|(key, value)| (key.clone(), value.clone())).collect(),
        )
        .to_string(),
        None => conversation.to_string(),
    }
}
