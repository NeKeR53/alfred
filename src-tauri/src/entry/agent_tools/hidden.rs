//! Modules secrets : ce qu’un agent sur un modèle public ne vise pas et ne lit pas dans un résultat.

use serde_json::Value;

/// Module secret que visent les arguments d’un outil (`module`, ou « module/… » dans `page`, `reference`,
/// `function`, `event`, `state`).
pub(crate) fn secret_target(hidden: &std::collections::BTreeSet<String>, args: &Value) -> Option<String> {
    if hidden.is_empty() {
        return None;
    }
    ["module", "page", "reference", "function", "event", "state", "name"].into_iter().find_map(|field| {
        let text = args.get(field)?.as_str()?;
        let module = if field == "module" { text } else { text.split_once('/')?.0 };
        hidden.contains(module).then(|| module.to_string())
    })
}

/// Retire d’un résultat en liste (`entries`, ou un tableau) les lignes d’un module secret.
pub(crate) fn without_hidden(hidden: &std::collections::BTreeSet<String>, mut result: Value) -> Value {
    let secret = |entry: &Value| {
        ["module", "page", "subject", "reference"].into_iter().any(|field| {
            entry.get(field).and_then(Value::as_str).is_some_and(|text| hidden.contains(text.split('/').next().unwrap_or(text)))
        })
    };
    if let Some(list) = result.as_array_mut() {
        list.retain(|entry| !secret(entry));
    }
    if let Some(list) = result.get_mut("entries").and_then(Value::as_array_mut) {
        list.retain(|entry| !secret(entry));
    }
    result
}
