//! Les références et les conditions des étapes.

use crate::kernel::error::{AppError, AppResult};
use serde_json::Value;

/// Clé de l’entrée réservée à ce que le déclencheur apporte (corps d’un appel HTTP, données d’un script).
pub const EVENT_KEY: &str = "event";

/// Ce que les références d’une étape lisent : les données du déclencheur, les sorties des étapes déjà passées.
#[derive(Debug, Default, Clone)]
pub(super) struct Context {
    pub(super) event: Value,
    /// Sortie de chaque étape, dans l’ordre ; `null` pour une étape passée.
    pub(super) steps: Vec<Value>,
    /// Sortie de la dernière étape lancée.
    pub(super) prev: Value,
}

/// Une référence : `$prev`, `$event` ou `$steps.N` (N à partir de 1), suivie d’un chemin `.cle.0.autre`.
pub(super) fn parse_reference(text: &str, step_index: usize) -> AppResult<(String, Option<usize>, Vec<String>)> {
    let bad = || {
        AppError::new(format!(
            "Référence invalide : « {text} ». Attendu $prev, $event ou $steps.N, suivi d’un chemin (.cle.0)."
        ))
    };
    let body = text.strip_prefix('$').ok_or_else(bad)?;
    let mut parts = body.split('.');
    let root = parts.next().ok_or_else(bad)?.to_string();
    let mut index = None;
    match root.as_str() {
        "prev" | "event" => {}
        "steps" => {
            let n: usize = parts.next().and_then(|n| n.parse().ok()).ok_or_else(bad)?;
            if n == 0 || n > step_index {
                return Err(AppError::new(format!(
                    "« {text} » : l’étape {} ne peut lire que les étapes 1 à {step_index}.",
                    step_index + 1
                )));
            }
            index = Some(n - 1);
        }
        _ => return Err(bad()),
    }
    let path: Vec<String> = parts.map(str::to_string).collect();
    if path.iter().any(String::is_empty) {
        return Err(bad());
    }
    Ok((root, index, path))
}

pub(super) fn is_reference(text: &str) -> bool {
    ["$prev", "$event", "$steps."].iter().any(|start| text.starts_with(start))
}

pub(super) fn resolve(context: &Context, text: &str) -> Value {
    let Ok((root, index, path)) = parse_reference(text, context.steps.len()) else { return Value::Null };
    let mut value = match (root.as_str(), index) {
        ("prev", _) => &context.prev,
        ("event", _) => &context.event,
        (_, Some(index)) => context.steps.get(index).unwrap_or(&Value::Null),
        _ => &Value::Null,
    };
    for key in &path {
        value = match value {
            Value::Object(map) => map.get(key).unwrap_or(&Value::Null),
            Value::Array(items) => key.parse::<usize>().ok().and_then(|i| items.get(i)).unwrap_or(&Value::Null),
            _ => &Value::Null,
        };
    }
    value.clone()
}

/// Remplace dans l’entrée chaque texte qui est une référence entière par la valeur lue ; `$$` garde un `$`.
pub(super) fn substitute(context: &Context, value: &Value) -> Value {
    match value {
        Value::String(text) if text.starts_with("$$") => Value::String(text[1..].to_string()),
        Value::String(text) if is_reference(text) => resolve(context, text),
        Value::Array(items) => Value::Array(items.iter().map(|item| substitute(context, item)).collect()),
        Value::Object(map) => Value::Object(map.iter().map(|(k, v)| (k.clone(), substitute(context, v))).collect()),
        other => other.clone(),
    }
}

/// Références d’une entrée, pour les vérifier à l’enregistrement.
pub(super) fn references(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::String(text) if !text.starts_with("$$") && text.starts_with('$') => found.push(text.clone()),
        Value::Array(items) => items.iter().for_each(|item| references(item, found)),
        Value::Object(map) => map.values().for_each(|item| references(item, found)),
        _ => {}
    }
}

/// Un texte qui contient une référence sans en être une (« Il y a $prev.total notes ») part tel quel : l’utilisateur
/// lirait `$prev.total`. Rend le premier, pour le dire à l’enregistrement.
pub(super) fn mixed_text(value: &Value) -> Option<&str> {
    match value {
        Value::String(text) if !text.starts_with('$') || text.contains(char::is_whitespace) => {
            ["$prev", "$event", "$steps."].iter().any(|name| text.contains(name)).then_some(text.as_str())
        }
        Value::Array(items) => items.iter().find_map(mixed_text),
        Value::Object(map) => map.values().find_map(mixed_text),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Op {
    Eq,
    Ne,
    Gt,
    Gte,
    Lt,
    Lte,
    Contains,
    Exists,
    Empty,
    NotEmpty,
}

/// Une condition : une seule comparaison, `<référence> <opérateur> [valeur]`. Pas de `et`, pas de `ou` : une étape
/// de plus suffit.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Condition {
    pub(super) reference: String,
    pub(super) op: Op,
    pub(super) value: Value,
}

pub(super) const CONDITION_HELP: &str = "Forme attendue : « $prev.total > 0 », « $event.body.type == \"paiement\" », « $steps.1.items non-vide », « $prev.erreur existe ». Opérateurs : == != > >= < <= contient existe vide non-vide.";

pub(super) fn parse_condition(text: &str, step_index: usize) -> AppResult<Condition> {
    let text = text.trim();
    let (reference, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    parse_reference(reference, step_index)
        .map_err(|error| AppError::new(format!("Condition « {text} » : {} {CONDITION_HELP}", error.message)))?;
    let rest = rest.trim();
    let bad = || AppError::new(format!("Condition invalide : « {text} ». {CONDITION_HELP}"));
    let unary = [("existe", Op::Exists), ("non-vide", Op::NotEmpty), ("vide", Op::Empty)];
    if let Some((_, op)) = unary.iter().find(|(word, _)| rest == *word) {
        return Ok(Condition { reference: reference.into(), op: *op, value: Value::Null });
    }
    let binary = [
        (">=", Op::Gte),
        ("<=", Op::Lte),
        ("!=", Op::Ne),
        ("==", Op::Eq),
        (">", Op::Gt),
        ("<", Op::Lt),
        ("=", Op::Eq),
        ("contient", Op::Contains),
    ];
    let (word, op) = binary.iter().find(|(word, _)| rest.starts_with(word)).ok_or_else(bad)?;
    let literal = rest[word.len()..].trim();
    if literal.is_empty() {
        return Err(bad());
    }
    let value = serde_json::from_str(literal).unwrap_or_else(|_| Value::String(literal.to_string()));
    Ok(Condition { reference: reference.into(), op: *op, value })
}

pub(super) fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

pub(super) fn is_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(map) => map.is_empty(),
        _ => false,
    }
}

pub(super) fn same(left: &Value, right: &Value) -> bool {
    match (number(left), number(right)) {
        (Some(a), Some(b)) if left.is_number() || right.is_number() => a == b,
        _ => left == right,
    }
}

pub(super) fn holds(condition: &Condition, context: &Context) -> bool {
    let actual = resolve(context, &condition.reference);
    let order = || match (number(&actual), number(&condition.value)) {
        (Some(a), Some(b)) => a.partial_cmp(&b),
        _ => match (&actual, &condition.value) {
            (Value::String(a), Value::String(b)) => Some(a.cmp(b)),
            _ => None,
        },
    };
    use std::cmp::Ordering::*;
    match condition.op {
        Op::Eq => same(&actual, &condition.value),
        Op::Ne => !same(&actual, &condition.value),
        Op::Gt => order() == Some(Greater),
        Op::Gte => matches!(order(), Some(Greater | Equal)),
        Op::Lt => order() == Some(Less),
        Op::Lte => matches!(order(), Some(Less | Equal)),
        Op::Contains => match (&actual, &condition.value) {
            (Value::String(text), Value::String(part)) => text.contains(part.as_str()),
            (Value::Array(items), value) => items.iter().any(|item| same(item, value)),
            (Value::Object(map), Value::String(key)) => map.contains_key(key),
            _ => false,
        },
        Op::Exists => !actual.is_null(),
        Op::Empty => is_empty(&actual),
        Op::NotEmpty => !is_empty(&actual),
    }
}
