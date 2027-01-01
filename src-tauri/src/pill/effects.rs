//! Ce qui suit un changement d’état : les effets, et les demandes venues du reste d’Alfred.

use crate::kernel::error::AppError;
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;
use serde_json::Value;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;
use super::{CONVERSATION_SETTING, Effect, OPEN_EVENT, UNDO_MS, ask_agent, background, hearing, now_ms, orders, other_leader, perform, pill, questions, speak_reply, tell, voiced, voices, publish, send};

/// Conversation « Pastille » de l’agent Alfred : celle gardée, ou un identifiant neuf que la coquille créera.
pub(super) fn pill_conversation(state: &AppState) -> AppResult<String> {
    let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
    if let Some(id) = crate::kernel::app_db::get_setting(&db, CONVERSATION_SETTING)?.and_then(|value| value.as_str().map(str::to_string)) {
        return Ok(id);
    }
    let id = format!("pastille-{}", uuid::Uuid::new_v4().simple());
    crate::kernel::app_db::set_setting(&db, CONVERSATION_SETTING, &json!(id))?;
    Ok(id)
}

/// Fait ce que le changement demande, hors du verrou.
pub(super) fn run(state: &Arc<AppState>, effect: Effect) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + '_>> {
    Box::pin(async move {
        match effect {
            Effect::None => publish(state, false),
            Effect::Approval { id, option } => {
                state.port::<dyn crate::agents::api::Approvals>().answer(&id, &option);
                publish(state, false);
            }
            Effect::Open { conversation } => {
                // Une réunion annoncée se montre en grand, sans ouvrir l’application.
                if let Some((meeting, view)) = hearing::offered(&conversation) {
                    hearing::enlarge(state, Some(meeting), Some(view));
                    return publish(state, false);
                }
                let conversation = match conversation {
                    empty if empty.is_empty() => pill_conversation(state).unwrap_or(empty),
                    known => known,
                };
                state.emit(OPEN_EVENT, open_target(&conversation));
                state.port::<dyn crate::kernel::contracts::app::MainWindow>().open(crate::kernel::contracts::app::Reason::Conversation);
                publish(state, false);
            }
            Effect::Reveal => {
                publish(state, false);
                state.port::<dyn crate::kernel::contracts::app::MainWindow>().open(crate::kernel::contracts::app::Reason::Voice);
            }
            Effect::Order(order) => {
                publish(state, false);
                orders::carry_out(state, order);
            }
            Effect::Closed { conversation, text } => {
                publish(state, false);
                let state = state.clone();
                background(async move {
                    let told = ask_agent(&state, uuid::Uuid::new_v4().to_string(), &conversation, false, text, Vec::new(), questions::Said::default(), None).await;
                    if let Err(error) = told {
                        log::warn!("Question fermée, sans trace chez l’agent : {}", error.message);
                    }
                });
            }
            Effect::Delay { id } => {
                publish(state, false);
                let state = state.clone();
                background(async move {
                    tokio::time::sleep(Duration::from_millis(UNDO_MS as u64)).await;
                    let effect = pill().undo_expired(&id);
                    run(&state, effect).await;
                });
            }
            Effect::Own(step) => {
                publish(state, false);
                let state = state.clone();
                background(async move { voices::perform(&state, step).await });
            }
            Effect::Run { question, answer, contexts } => {
                publish(state, false);
                let generation = pill().generation;
                let state = state.clone();
                background(async move {
                    let voiced = voiced(&contexts);
                    let started = now_ms();
                    let (said, rest) = perform(&state, generation, *question, answer, contexts).await;
                    if let (true, Some(said)) = (voiced, &said) {
                        speak_reply(&state, generation, "", said, started, false, false, None, None).await;
                    }
                    if let Effect::Send { conversation, text, question, contexts, said } = rest {
                        send(&state, generation, conversation, text, question, contexts, said).await;
                    }
                });
            }
            Effect::Send { conversation, text, question, contexts, said } => {
                // La réponse va à l’agent qui a posé la question : c’est lui qui travaille, pas Alfred (AP-64).
                if conversation.as_deref().is_some_and(|id| crate::kernel::blocking::run(|| other_leader(state, id)).is_some()) {
                    pill().hand_over();
                }
                publish(state, false);
                let generation = pill().generation;
                let state = state.clone();
                background(async move { send(&state, generation, conversation, text, question, contexts, said).await });
            }
        }
    })
}

/// Un agent travaille, ou s’est arrêté (`activities::work`).
pub(super) fn agent_works(state: &AppState, agent: &str, busy: bool) {
    let changed = pill().agent_works(agent, busy);
    if changed {
        publish(state, false);
    }
}

/// Le numéro de la dernière nouvelle de cette conversation : sa ligne dans la cloche est la même (AP-130).
pub(crate) fn news_of(conversation: &str) -> Option<String> {
    pill().news_line(conversation, None)
}

/// La fin de ce tour ne se dit à voix haute qu’une fois (AP-161).
pub(crate) fn first_aloud(conversation: &str, turn: Option<&str>) -> bool {
    pill().says_first(conversation, turn)
}

/// Ce que la fenêtre principale ouvre : une conversation, ou le fil d’un agent.
pub(super) fn open_target(target: &str) -> Value {
    if let Some(page) = target.strip_prefix(tell::PAGE_TARGET) {
        return json!({ "page": page });
    }
    match target.strip_prefix(tell::AGENT_TARGET) {
        Some(agent) => json!({ "agent": agent }),
        None => json!({ "conversation": target }),
    }
}
