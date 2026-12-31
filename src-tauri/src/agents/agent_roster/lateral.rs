//! Entre agents : questions et informations, gardées jusqu’à leur dépôt par la coquille (AP-8, AP-15).

use super::*;

/// Ce que la coquille écoute pour déposer les messages entre agents.
pub(super) const LATERAL_EVENT: &str = "agent:lateral";

/// Au-delà de tant de messages entre deux agents sur la fenêtre, la réponse le signale : une boucle se voit. Rien n’est
/// refusé (AP-101).
pub(super) const LATERAL_BUSY: i64 = 20;

pub(super) const LATERAL_WINDOW_MS: i64 = 10 * 60 * 1000;

pub(super) const MAX_MESSAGE: usize = 4_000;

/// Met un message dans la file des échanges, que la coquille dépose (`claim_lateral`). `kind` : `question`,
/// `information`, ou `mission` (demande de mission pour Alfred, `agent_missions.rs`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn queue_lateral(
    state: &AppState,
    id: &str,
    from: &str,
    from_conversation: &str,
    to: &str,
    kind: &str,
    text: &str,
    reply_to: Option<&str>,
) -> AppResult<()> {
    let space = state.space()?;
    store::insert_pending(&lateral_db(&space)?, id, from, from_conversation, to, kind, text, reply_to, crate::kernel::clock::now_millis())?;
    state.emit(LATERAL_EVENT, json!({ "id": id }));
    Ok(())
}

/// Garde un message entre agents, Alfred compris. `kind` : `question` ou `information`.
pub(super) fn send_lateral(state: &AppState, conversation: &str, kind: &str, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    let from = agent_of(state, conversation);
    let to = trash::successor(state, &arg::<String>(args, "agent")?);
    if to == from {
        return Err(AppError::new("Un agent ne s’écrit pas à lui-même."));
    }
    let target = usable(state, &to)?;
    let text = trimmed(&arg::<String>(args, if kind == "question" { "question" } else { "text" })?);
    if text.is_empty() || text.len() > MAX_MESSAGE {
        return Err(AppError::new("Un message entre agents compte de 1 à 4 000 caractères."));
    }
    let reply_to: Option<String> = opt_arg(args, "replyTo")?;
    let db = lateral_db(&space)?;
    let now = crate::kernel::clock::now_millis();
    let recent = store::pair_count(&db, &from, &to, now - LATERAL_WINDOW_MS)?;
    let hint = (recent >= LATERAL_BUSY).then(|| format!("{recent} messages entre vous en 10 minutes : n’en ajoute que s’il le faut."));
    // Un délégué finit avant la réponse : elle ira à la conversation en haut de la chaîne.
    let root = crate::agents::delegation::root_coordinator(state, conversation);
    let conversation = root.as_deref().unwrap_or(conversation);
    if let Some(reply_to) = &reply_to {
        let asked = store::asker(&db, reply_to, &from)?;
        if asked.as_deref() != Some(to.as_str()) {
            return Err(AppError::new("Cette réponse ne correspond à aucune question que cet agent t’a posée."));
        }
    }
    let id = uuid::Uuid::new_v4().to_string();
    store::insert_pending(&db, &id, &from, conversation, &to, kind, &text, reply_to.as_deref(), now)?;
    let summary = crate::kernel::i18n::fr(format!("{} → {} : {kind}", from, to));
    state.port::<dyn crate::functions::api::Functions>().record(state, crate::functions::api::Line { kind: "agent", subject: &format!("agent:{from}"), ok: true, duration_ms: None, summary: &summary, detail: None });
    // Ligne repliée dans le fil d’Alfred (AP-16) : elle ne le réveille pas.
    let trace = match (kind, &reply_to) {
        ("question", _) => crate::agents::agent_traces::Kind::Question,
        (_, Some(_)) => crate::agents::agent_traces::Kind::Answer,
        _ => crate::agents::agent_traces::Kind::Information,
    };
    crate::agents::agent_traces::record(state, trace, &from, &to, &text);
    state.emit(LATERAL_EVENT, json!({ "id": id }));
    Ok(json!({
        "id": id,
        "hint": hint,
        "next": if kind == "question" && root.is_some() {
            format!("Question transmise à {}. Sa réponse arrivera à ta coordinatrice : finis ta tâche sans l’attendre.", target.definition.name)
        } else if kind == "question" {
            format!("Question transmise à {}. Sa réponse arrivera plus tard, comme un message : termine ton tour.", target.definition.name)
        } else {
            format!("Information transmise à {}.", target.definition.name)
        },
    }))
}

/// Messages rendus par une lecture de la file ; la coquille relit tant que la page est pleine.
pub(super) const LATERAL_PAGE: i64 = 50;

/// `roster.lateral.claim` : messages en attente, prêts à être déposés par la coquille. Chacun dit la conversation où
/// il va : la conversation d’origine d’une question pour sa réponse ; absente, le fil de l’agent visé (AP-15). La
/// lecture ne change rien : un message reste en attente jusqu’à `roster.lateral.delivered`. `skip` : ceux que la
/// coquille a déjà essayés, pour avoir les suivants.
pub fn claim_lateral(state: &AppState, skip: &[String]) -> AppResult<Value> {
    let Some(space) = state.try_space() else { return Ok(json!([])) };
    let db = lateral_db(&space)?;
    let pending = store::pending(&db, &json!(skip).to_string(), LATERAL_PAGE)?;
    let agents: std::collections::HashMap<String, Definition> =
        all(state)?.into_iter().map(|agent| (agent.definition.id.clone(), agent.definition)).collect();
    let name = |id: &str| agents.get(id).map(|definition| definition.name.clone()).unwrap_or_else(|| id.to_string());
    let mut claimed = Vec::new();
    for (id, from, to, kind, text, reply_to) in pending {
        // Demande de mission (AP-16) : elle va à Alfred, qui décide, dans son fil.
        let to = if kind == "mission" { ALFRED.to_string() } else { to };
        let origin: Option<String> = match &reply_to {
            Some(question) => store::origin_conversation(&db, question)?,
            None => None,
        };
        let message = match (kind.as_str(), &reply_to) {
            ("mission", _) => crate::agents::agent_missions::message_for_alfred(state, &id).unwrap_or(text),
            ("question", _) => format!(
                "[Question de {} ({from})] {text}\n\nRéponds brièvement par `alfred tell_agent --agent {from} --reply-to {id} \"…\"`, sans engager de travail hors de ta mission.",
                name(&from)
            ),
            (_, Some(_)) => format!("[Réponse de {} ({from})] {text}", name(&from)),
            _ => format!("[Information de {} ({from})] {text}\n\nTu n’as pas à répondre ; garde-la dans ton carnet si elle sert ta mission.", name(&from)),
        };
        claimed.push(json!({
            "id": id,
            "agent": to,
            "agentName": name(&to),
            "peer": from,
            "peerName": name(&from),
            "conversation": origin,
            "reply": reply_to.is_some(),
            "text": message,
            // Harnais de l’agent visé : son fil le prend, s’il faut le créer.
            "provider": agents.get(&to).and_then(|definition| definition.provider.clone()),
            "model": agents.get(&to).and_then(|definition| definition.model.clone()),
            "effort": agents.get(&to).and_then(|definition| definition.effort.clone()),
        }));
    }
    Ok(Value::from(claimed))
}

/// Ce message entre agents informe son destinataire ou lui rend une réponse : il peut dire que l’utilisateur a déjà
/// répondu à une question (AP-158).
pub fn lateral_informs(state: &AppState, id: &str) -> bool {
    let Some(space) = state.try_space() else { return false };
    let read = lateral_db(&space).and_then(|db| store::informs(&db, id));
    read.unwrap_or_else(|error| {
        log::warn!("Message entre agents illisible : {}", error.message);
        None
    }) == Some(true)
}

/// `roster.lateral.delivered` : la coquille a déposé ce message, il ne repart plus. Rejouable.
pub(super) fn lateral_delivered(state: &AppState, id: &str) -> AppResult<Value> {
    let Some(space) = state.try_space() else { return Ok(Value::Null) };
    store::mark_delivered(&lateral_db(&space)?, id)?;
    Ok(Value::Null)
}

/// Pour les tests : lit la file et confirme chaque message, comme une coquille qui dépose tout.
#[cfg(test)]
pub fn deliver_lateral_for_test(state: &AppState) -> Value {
    let claimed = claim_lateral(state, &[]).unwrap();
    for message in claimed.as_array().unwrap() {
        lateral_delivered(state, message["id"].as_str().unwrap()).unwrap();
    }
    claimed
}
