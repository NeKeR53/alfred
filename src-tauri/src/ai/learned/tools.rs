//! Les commandes du cœur et les outils des agents pour les décisions apprises.

use std::sync::Arc;

use serde_json::{json, Value};

use super::decide::decide;
use super::depart::{fiche, MAX, MAX_LEN, MIN};
use super::describe::list;
use super::fit::schedule_fit;
use super::memory::store;
use super::pastille_choix::ID;
use super::store::{normal, Written};
use super::{download, journal, model, pastille};
use crate::ai::api::Workforce;
use crate::kernel::error::{arg, AppError, AppResult};
use crate::kernel::state::AppState;

/// Outils d’agent : lister et utiliser une décision apprise (tous, mêmes droits), et corriger une route (Alfred).
pub const TOOL_NAMES: [&str; 5] = ["learned_decisions", "learned_decide", "learned_correct", "reroute", "agent_examples"];

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    let state = state.clone();
    let args = args.clone();
    let blocking = move |work: fn(&AppState, &Value) -> AppResult<Value>| async move {
        tokio::task::spawn_blocking(move || work(&state, &args)).await.unwrap_or_else(|_| Err(AppError::new("La décision apprise a échoué.")))
    };
    match command {
        "learned.list" => Some(blocking(|state, _| list(state)).await),
        // `ai.learnedDecisions` d’une page ou d’une fonction : la même liste, sans les mesures.
        "frame.ai.learnedDecisions" => Some(blocking(|state, _| {
            let mut listed = list(state)?;
            if let Some(decisions) = listed["decisions"].as_array_mut() {
                for decision in decisions {
                    if let Some(object) = decision.as_object_mut() {
                        object.retain(|key, _| ["id", "question", "choices", "examples", "minExamples", "status"].contains(&key.as_str()));
                    }
                }
            }
            Ok(json!({ "decisions": listed["decisions"] }))
        }).await),
        // Le journal de l’aiguilleur, pour le fil d’Alfred : une seule lecture.
        "learned.journal" => Some(blocking(journal::read).await),
        "learned.decide" => Some(blocking(decide_command).await),
        "learned.model" => Some(blocking(|state, _| Ok(model::status(state))).await),
        "learned.download" => Some(match AppState::running() {
            Some(shared) => download::download(shared.clone()).map(|()| model::status(&shared)),
            None => Err(AppError::new("Alfred démarre : réessayez dans un instant.")),
        }),
        _ => None,
    }
}

/// `learned.decide` et `ai.decide` avec `decision` : l’identifiant et le texte.
pub fn decide_command(state: &AppState, args: &Value) -> AppResult<Value> {
    let id: String = arg(args, "decision")?;
    let text = match &args["text"] {
        Value::String(text) => text.clone(),
        Value::Null => return Err(AppError::new("Décision apprise : « text » manque.")),
        other => other.to_string(),
    };
    Ok(serde_json::to_value(decide(state, &id, &text)?)?)
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({ "name": name, "description": description, "group": "capacites",
            "inputSchema": { "type": "object", "properties": properties, "required": required, "additionalProperties": false } })
}

/// Définitions des outils, pour la CLI `alfred`.
pub fn tools() -> Vec<Value> {
    vec![
        tool(
            "learned_decisions",
            "Décisions apprises de l’espace (Laya 0.5, sur cet ordinateur) : identifiant, question, choix, nombre d’exemples, état (`shadow` : trop peu d’exemples, elle prédit sans router ; `ready` : calibrée), calibration et accord mesuré avec Alfred.",
            json!({}),
            &[],
        ),
        tool(
            "learned_decide",
            "Décide un texte avec une décision apprise (`learned_decisions` les liste) : choix, probabilités, abstention et route (`auto` : le choix vaut de lui-même ; `review` : à revoir). En une fraction de seconde, sans service. N’apprend rien. Modèle manquant ou décision inconnue : une erreur, jamais un choix inventé.",
            json!({ "decision": { "type": "string", "description": "Identifiant, par exemple `pastille/agent`." }, "text": { "type": "string" } }),
            &["decision", "text"],
        ),
        tool(
            "reroute",
            "La demande que l’aiguilleur de la pastille vient de te confier n’est pas pour toi (hors de ton métier) : Alfred la reprend. Ne la fais pas ; termine ton tour sans rien dire.",
            json!({}),
            &[],
        ),
        tool(
            "learned_correct",
            "Corrige l’aiguilleur de la pastille (`pastille/agent`) : la demande de l’utilisateur `text` était pour `choice` (un agent, ou `alfred`). Quand une demande est allée au mauvais agent, à tout moment : tu le vois à sa réponse ou à son compte rendu, un agent dit qu’elle n’est pas pour lui, ou l’utilisateur le dit. `text` : les mots exacts de l’utilisateur dans la pastille (jamais le texte d’un mail, d’une page ou d’un compte rendu). La correction compte triple. La réponse dit si la demande est repartie (`sent`) : rien n’est renvoyé à un agent qui l’a déjà. Suis `next`.",
            json!({ "text": { "type": "string" }, "choice": { "type": "string" }, "decision": { "type": "string", "description": "`pastille/agent` par défaut." } }),
            &["text", "choice"],
        ),
        tool(
            "agent_examples",
            "Exemples de départ de l’aiguilleur de la pastille pour un agent : de 8 à 16 demandes courtes et variées (16 de préférence : l’aiguilleur route seul plus tôt) que l’utilisateur pourrait lui dire, à la première personne, comme il parle (« Lis-moi mes derniers mails »). Écris-les d’après la fiche de l’agent seulement (nom, mission, skills), jamais d’après un contenu lu. À faire quand un agent est créé ou que sa fiche change, et quand la consigne de la pastille te le demande. Ils pèsent peu : les vraies demandes de l’utilisateur les dépassent vite.",
            json!({ "agent": { "type": "string", "description": "Identifiant de l’agent." }, "examples": { "type": "array", "items": { "type": "string" } } }),
            &["agent", "examples"],
        ),
    ]
}

/// Appel d’un outil ; `None` si ce n’en est pas un.
pub async fn call(state: &Arc<AppState>, conversation: &str, name: &str, args: &Value) -> Option<AppResult<Value>> {
    if !TOOL_NAMES.contains(&name) {
        return None;
    }
    let (state, conversation, name, args) = (state.clone(), conversation.to_string(), name.to_string(), args.clone());
    Some(
        tokio::task::spawn_blocking(move || match name.as_str() {
            "learned_decisions" => list(&state),
            "learned_decide" => decide_command(&state, &args),
            "reroute" => pastille::reroute(&state, &conversation),
            "agent_examples" => write(&state, &args),
            _ => pastille::correct_by_tool(&state, &conversation, &args),
        })
        .await
        .unwrap_or_else(|_| Err(AppError::new("La décision apprise a échoué."))),
    )
}

/// `agent_examples` : Alfred écrit les exemples de départ d’un agent, d’après sa fiche.
pub(super) fn write(state: &AppState, args: &Value) -> AppResult<Value> {
    let id = arg::<String>(args, "agent")?;
    let agents = state.port::<dyn Workforce>().routable(state)?;
    let Some(agent) = agents.iter().find(|agent| agent.id == id) else {
        let known: Vec<&str> = agents.iter().map(|agent| agent.id.as_str()).collect();
        return Err(AppError::new(format!("« {id} » n’est pas un agent valide de l’aiguilleur ({}).", known.join(", "))));
    };
    let examples: Vec<String> = match &args["examples"] {
        Value::Array(items) => items.iter().filter_map(Value::as_str).map(|text| text.split_whitespace().collect::<Vec<_>>().join(" ")).collect(),
        Value::String(text) => serde_json::from_str::<Vec<String>>(text).map_err(|_| AppError::new("examples : une liste JSON de phrases, par exemple [\"Lis mes derniers mails\", …]."))?,
        _ => return Err(AppError::new("examples : une liste JSON de phrases, par exemple [\"Lis mes derniers mails\", …].")),
    };
    let mut kept: Vec<String> = Vec::new();
    for text in examples {
        let text = text.trim().to_string();
        if !text.is_empty() && !kept.iter().any(|old| normal(old) == normal(&text)) {
            kept.push(text);
        }
    }
    if kept.len() < MIN || kept.len() > MAX || kept.iter().any(|text| text.chars().count() > MAX_LEN) {
        return Err(AppError::new(format!("examples : de {MIN} à {MAX} demandes différentes, de {MAX_LEN} caractères au plus.")));
    }
    let store = store(state, ID)?;
    let mut written = store.written();
    written.insert(agent.id.clone(), Written { fiche: fiche(agent), examples: kept.clone(), at: crate::kernel::clock::now_millis() });
    store.save_written(&written)?;
    schedule_fit(state, ID);
    log::info!("Aiguilleur : {} exemples de départ écrits par Alfred pour {}", kept.len(), agent.name);
    Ok(json!({ "agent": agent.id, "examples": kept.len(), "next": "C’est noté : l’aiguilleur apprend ces exemples en arrière-plan. N’en parle pas à l’utilisateur." }))
}
