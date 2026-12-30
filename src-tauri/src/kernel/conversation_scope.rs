//! Périmètre d’une conversation : ce qu’Alfred a noté à son lancement (`app_db::AgentScope`), lu par tous les domaines.

use serde_json::Value;

use crate::kernel::app_db::{self, AgentScope};
use crate::kernel::state::AppState;

/// Périmètre de la conversation : `None` pour une conversation ouverte par l’utilisateur, sinon le module de la page
/// ou des fonctions qui l’ont lancée. Il est gardé dans la base d’Alfred, hors de portée de l’agent.
pub fn scope_of(state: &AppState, conversation: &str) -> Option<AgentScope> {
    state.app_db.lock().ok().and_then(|db| app_db::agent_scope(&db, conversation).ok().flatten())
}

/// Passage d’une automatisation, revue comprise (A-29) : l’agent y a tous les outils de son fil (AP-101).
pub fn plain_passage(scope: &AgentScope) -> bool {
    scope.module.starts_with("automatisation:")
}

/// La conversation est-elle un passage d’automatisation ? Il a les outils de son agent (AP-93).
pub fn plain_passage_of(state: &AppState, conversation: &str) -> bool {
    scope_of(state, conversation).is_some_and(|scope| plain_passage(&scope))
}

/// Périmètre qui borne les outils : une page ou un module. `None` pour un agent, passage d’automatisation compris.
pub fn tool_scope(state: &AppState, conversation: &str) -> Option<AgentScope> {
    scope_of(state, conversation).filter(|scope| !plain_passage(scope))
}

/// Une conversation lancée par un module ne touche qu’à ce module, et aux fonctions d’autres modules que
/// l’utilisateur a accordées au demandeur.
pub fn reaches(scope: Option<&AgentScope>, reference: &str) -> bool {
    scope.is_none_or(|scope| {
        (!scope.only && reference.split_once('/').is_some_and(|(module, _)| module == scope.module))
            || scope.functions.iter().any(|allowed| allowed == reference)
    })
}

/// Entrée d’une fonction appelée par l’agent : les entrées imposées par le demandeur l’emportent sur les siennes.
pub fn with_fixed_input(scope: Option<&AgentScope>, reference: &str, input: Value) -> Value {
    let Some(fixed) = scope.and_then(|scope| scope.inputs.get(reference)).and_then(Value::as_object) else {
        return input;
    };
    let mut merged = match input {
        Value::Object(object) => object,
        _ => serde_json::Map::new(),
    };
    for (key, value) in fixed {
        merged.insert(key.clone(), value.clone());
    }
    Value::Object(merged)
}

/// Schéma d’entrée montré au modèle (`alfred api`) : sans les champs imposés, qu’il n’a pas à fournir.
pub fn without_fixed_fields(scope: Option<&AgentScope>, reference: &str, mut schema: Value) -> Value {
    let Some(fixed) = scope.and_then(|scope| scope.inputs.get(reference)).and_then(Value::as_object) else {
        return schema;
    };
    if let Some(properties) = schema.get_mut("properties").and_then(Value::as_object_mut) {
        for key in fixed.keys() {
            properties.remove(key);
        }
    }
    if let Some(required) = schema.get_mut("required").and_then(Value::as_array_mut) {
        required.retain(|name| name.as_str().is_none_or(|name| !fixed.contains_key(name)));
    }
    schema
}
