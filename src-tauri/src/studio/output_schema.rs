//! La forme d’une sortie, comparée au schéma que déclare sa fonction.

use serde_json::Value;

fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(number) if number.is_i64() || number.is_u64() => "integer",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn type_matches(expected: &str, value: &Value) -> bool {
    let actual = type_name(value);
    expected == actual || (expected == "number" && actual == "integer")
}

/// Vérification simple d’un schéma JSON : `type`, `enum`, `const`, `required`, `properties`, `items`. Le reste est
/// ignoré. Chaque écart s’ajoute à `out` avec son chemin.
pub(super) fn schema_errors(schema: &Value, value: &Value, path: &str, out: &mut Vec<String>) {
    let Some(schema) = schema.as_object() else { return };
    if out.len() >= 20 {
        return;
    }
    let place = if path.is_empty() { "la sortie".to_string() } else { format!("« {path} »") };
    let types: Vec<&str> = match schema.get("type") {
        Some(Value::String(kind)) => vec![kind.as_str()],
        Some(Value::Array(kinds)) => kinds.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    if !types.is_empty() && !types.iter().any(|kind| type_matches(kind, value)) {
        out.push(format!("{place} devrait être de type {}, elle est de type {}.", types.join(" ou "), type_name(value)));
        return;
    }
    if let Some(Value::Array(allowed)) = schema.get("enum") {
        if !allowed.contains(value) {
            out.push(format!("{place} vaut {value}, hors des valeurs permises."));
        }
    }
    if let Some(expected) = schema.get("const") {
        if expected != value {
            out.push(format!("{place} vaut {value} au lieu de {expected}."));
        }
    }
    let join = |key: &str| if path.is_empty() { key.to_string() } else { format!("{path}.{key}") };
    if let Value::Object(map) = value {
        for required in schema.get("required").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            if !map.contains_key(required) {
                out.push(format!("« {} » est requis par le schéma de sortie et manque.", join(required)));
            }
        }
        if let Some(Value::Object(properties)) = schema.get("properties") {
            for (key, child) in properties {
                if let Some(inner) = map.get(key) {
                    schema_errors(child, inner, &join(key), out);
                }
            }
        }
    }
    if let (Value::Array(items), Some(item_schema)) = (value, schema.get("items")) {
        // Les premiers éléments suffisent à montrer un écart de forme.
        for (index, item) in items.iter().take(20).enumerate() {
            schema_errors(item_schema, item, &join(&index.to_string()), out);
        }
    }
}
