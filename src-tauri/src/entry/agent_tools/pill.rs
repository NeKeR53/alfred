//! La pastille : questions, gestes, affichage, réunion, activités. Chaque outil se déclare dans son module de `pill/`.

use serde_json::Value;
use super::family::{Call, Run};

pub(super) fn tools() -> Vec<Value> {
    let mut list = Vec::new();
    // Questions dans la pastille (AP-3).
    list.push(crate::pill::questions::tool());
    // Ce que voulaient les mots dits devant une question (AP-112).
    list.push(crate::pill::lessons::tool());
    // Les gestes d’affichage, comme l’utilisateur les fait (AP-171).
    list.push(crate::pill::orders::tool());
    // Retirer une question répondue ailleurs ou dépassée (AP-158).
    list.push(crate::pill::closing::tool());
    list.push(crate::desk::definition());
    // Réponse préparée pour une question posée en réunion (AP-13).
    list.push(crate::pill::meeting::tool());
    // Aide trouvée pendant la conversation continue (AP-146).
    list.push(crate::pill::live::tool());
    // Activités en arrière-plan dans la pastille (AP-10), créées à la volée par l’agent.
    list.extend(crate::pill::activities::tools());
    list
}

pub(super) fn call(call: Call<'_>) -> Option<Run<'_>> {
    let Call { state, conversation, name, args, .. } = call;
    Some(match call.name {
        "ask_user" => Box::pin(async move { crate::pill::ask(state, conversation, args).await }),
        "pill_gesture" => Box::pin(async move { crate::pill::lessons::agent_tool(state, conversation, args).await }),
        "screen" => Box::pin(async move { crate::pill::orders::agent_tool(state, conversation, args).await }),
        "close_question" => Box::pin(async move { crate::pill::closing::agent_tool(state, conversation, args).await }),
        "desk" => Box::pin(async move { crate::desk::agent_tool(state, args).await }),
        "say" => Box::pin(async move { crate::voice::reply::agent_tool(conversation, args) }),
        "meeting_reply" => Box::pin(async move { crate::pill::meeting::agent_tool(conversation, args) }),
        "conversation_help" => Box::pin(async move { crate::pill::live::agent_tool(conversation, args) }),
        "activity_start" | "activity_update" | "activity_end" => Box::pin(async move {
            let agent_id = crate::agents::agent_roster::agent_of(state, conversation);
            let source = crate::agents::agent_roster::find(state, &agent_id)
                .ok()
                .flatten()
                .map(|agent| agent.definition.name)
                .unwrap_or_else(|| "Alfred".to_string());
            crate::pill::activities::agent_tool(state, conversation, &source, name, args)
        }),
        _ => return None,
    })
}
