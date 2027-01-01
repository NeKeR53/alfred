//! Les décisions rendues par un service en ligne ou local, à la place du modèle d’Alfred.

use serde_json::Value;

use super::answers::{result_json, Answer};
use super::questions::{criterion, Request};
use super::spec::model_error;
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

/// Le service qui décide, s’il y en a un : pour un module, son choix ; sinon le réglage global. `None` : le modèle
/// local (ou son message d’installation). Un module qui déclare les décisions sans rien d’utilisable reçoit
/// l’erreur « à configurer ».
pub(super) fn provider(state: &AppState, module: Option<&str>) -> AppResult<Option<crate::ai::ai_providers::RemoteProvider>> {
    use crate::ai::ai_providers::{declares, resolve_blocking, resolve_for_module_blocking, Capability};
    let provider = match module {
        Some(module) => match resolve_for_module_blocking(state, module, Capability::Decisions) {
            Ok(provider) => provider,
            Err(error) if declares(state, module, Capability::Decisions) => return Err(error),
            Err(_) => return Ok(None),
        },
        None => resolve_blocking(state, Capability::Decisions)?,
    };
    Ok(provider.remote().cloned())
}

const SERVICE_PROMPT: &str = "Tu lis un texte et tu réponds à des questions fermées. Pour chaque question, donne la probabilité de chacune de ses options, dans l’ordre, entre 0 et 1, de somme 1. Réponds seulement par un objet JSON de la forme {\"answers\": {\"<identifiant>\": [p0, p1, …]}}.";

/// La consigne pour un service : le texte, puis chaque question avec ses options numérotées.
fn service_prompt(request: &Request) -> String {
    let mut prompt = format!("Texte :\n{}\n\nQuestions :\n", criterion(&request.state));
    for (id, question) in &request.questions {
        prompt.push_str(&format!("- {id} : {}\n", question.instructions));
        for (index, option) in question.options.iter().enumerate() {
            prompt.push_str(&format!("  {index}. {option}\n"));
        }
    }
    prompt
}

/// Probabilités d’une réponse de service : une liste, un objet `{ "probabilities": [...] }`, ou l’indice choisi.
fn service_probabilities(value: &Value, options: usize) -> Option<Vec<f64>> {
    let list = value.get("probabilities").unwrap_or(value);
    if let Some(items) = list.as_array() {
        let values: Vec<f64> = items.iter().map(|item| item.as_f64().unwrap_or(0.0).max(0.0)).collect();
        let sum: f64 = values.iter().sum();
        return (values.len() == options && sum > 0.0).then(|| values.iter().map(|value| value / sum).collect());
    }
    let chosen = value.get("choice").unwrap_or(value).as_u64()? as usize;
    (chosen < options).then(|| (0..options).map(|index| if index == chosen { 1.0 } else { 0.0 }).collect())
}

/// Décide par un service compatible OpenAI (`chat/completions`, réponse en JSON), avec la même forme de réponse que
/// le modèle local.
pub(super) fn decide_with_service(remote: &crate::ai::ai_providers::RemoteProvider, request: &Request) -> AppResult<Value> {
    use crate::ai::ai_providers::{block_on, chat, json_in, ChatMessage, ChatOptions};
    let messages = [ChatMessage::system(SERVICE_PROMPT), ChatMessage::user(service_prompt(request))];
    let text = block_on(chat(remote, &messages, ChatOptions { json: true, max_tokens: Some(1_000) })).map_err(|error| model_error(error.message))?;
    let value = json_in(&text).ok_or_else(|| model_error(format!("{} a répondu sans JSON lisible.", remote.host())))?;
    let answers = value.get("answers").unwrap_or(&value);
    let decoded = request
        .questions
        .iter()
        .map(|(id, question)| {
            let probabilities = answers
                .get(id)
                .and_then(|answer| service_probabilities(answer, question.options.len()))
                .ok_or_else(|| model_error(format!("{} n’a pas répondu à la question « {id} ».", remote.host())))?;
            // Les logarithmes des probabilités, décodés comme des logits à température 1 : mêmes probabilités.
            let logits: Vec<f32> = probabilities.iter().map(|p| p.max(1e-6).ln() as f32).collect();
            Ok((id.clone(), Answer::decode(question, &logits, 1.0, false)))
        })
        .collect::<AppResult<Vec<_>>>()?;
    Ok(result_json(request, &decoded))
}
