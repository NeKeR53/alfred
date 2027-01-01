//! Ce qu’Alfred dit à voix haute : la consigne jointe à une demande, et la réponse dite à la fin d’un tour.

use super::activities::live_view;
use crate::kernel::state::AppState;
use crate::voice::api::Origin;
use serde_json::Value;
use serde_json::json;
use std::collections::HashSet;
use std::sync::Arc;
use super::{Effect, Pill, Question, first_aloud, is_viewed, pill, tell, publish};

pub(super) fn voice_request(effect: &mut Effect) {
    if let Effect::Send { contexts, .. } | Effect::Run { contexts, .. } = effect {
        contexts.push(voice_context());
    }
}

pub(super) fn voice_context() -> Value {
    json!({
        "title": crate::voice::api::spoken::SPOKEN_CONTEXT_TITLE,
        "text": crate::voice::api::spoken::spoken_context_text(),
    })
}

/// La demande porte la consigne vocale : sa réponse se dit (AP-38). Chaque demande porte la sienne : la suivante ne
/// rend pas la première muette.
pub(super) fn voiced(contexts: &[Value]) -> bool {
    contexts.iter().any(|context| context["title"] == crate::voice::api::spoken::SPOKEN_CONTEXT_TITLE)
}

/// La question `ask_user` qu’une conversation a posée depuis `since`, à dire (AP-11) ; une seule fois.
pub(super) fn asked_since(conversation: &str, since: i64) -> Option<String> {
    let mut pill = pill();
    let (id, question) = pill.asked_since(conversation, since).map(|question| (question.id.clone(), question.question.clone()))?;
    let waiting: HashSet<String> = pill.queue.iter().map(|question| question.id.clone()).collect();
    pill.asked_aloud.retain(|known| waiting.contains(known));
    pill.asked_aloud.insert(id).then_some(question)
}

impl Pill {
    pub(super) fn asked_since(&self, conversation: &str, since: i64) -> Option<&Question> {
        self.queue
            .iter()
            .rev()
            // Écrite dans la réponse, la voix dit déjà la réponse entière (AP-150).
            .find(|question| question.is_from(conversation) && question.asked_at >= since && question.approval.is_none() && !question.from_reply)
    }
}

/// Ce que dit Alfred à la fin du tour d’une demande faite à la voix. Le travail confié ne s’annonce pas : seule une question
/// posée se dit (AP-58), ou ce que l’utilisateur a demandé à entendre. `working` : un sous-agent travaille encore.
pub(super) fn spoken(conversation: &str, started: i64, text: &str, asked: Option<String>, entrusts: bool, working: bool) -> Option<String> {
    let question = asked_since(conversation, started).or(asked);
    let origin = if entrusts { Origin::Typed } else { Origin::Voice };
    let text = if live_view::only_waits(text, working) { "" } else { text };
    super::ties::turn_phrase(conversation, started, text, question.as_deref(), origin)
}

/// Ce que dit Alfred à la fin d’un tour mené par la coquille (AP-134). `asked` : la question qui finit la réponse écrite.
pub fn end_of_turn(state: &AppState, conversation: &str, since: i64, text: &str, asked: Option<&str>, origin: Origin, working: bool) -> Option<String> {
    let asked = asked.map(crate::voice::api::spoken::speakable).filter(|asked| crate::voice::api::spoken::check(asked).is_ok());
    if origin == Origin::Voice {
        return spoken(conversation, since, text, asked, live_view::only_entrusts(conversation, since, text), working);
    }
    // Sa conversation sous les yeux, l’utilisateur y lit déjà la question.
    let question = if origin == Origin::Background || is_viewed(conversation) {
        None
    } else {
        // Un délégué pose sa question chez celle qui lui a confié la tâche (`ask`).
        let above = || asked_since(&crate::kernel::blocking::run(|| state.port::<dyn crate::agents::api::Delegations>().root_coordinator(state, conversation))?, since);
        asked_since(conversation, since).or_else(above).or(asked)
    };
    // Une phrase marquée `<say aloud>` se dit même à qui a écrit (AP-159).
    let text = if live_view::only_waits(text, working) { "" } else { text };
    let phrase = super::ties::turn_phrase(conversation, since, text, question.as_deref(), origin)?;
    // Un autre agent parle : la voix dit qui (AP-64).
    let from = crate::kernel::blocking::run(|| tell::worker(state, &state.port::<dyn crate::agents::api::Roster>().agent_of(state, conversation)));
    Some(tell::named(from.as_ref().map(|agent| agent.name.as_str()), &phrase))
}

/// Dit la réponse d’une demande partie à la voix, même si la pastille a été fermée ou reprise par une autre demande
/// depuis (AP-38) : son compte rendu paraît, la voix le dit aussi, à son tour.
/// `from` : l’agent qui répond, si ce n’est pas Alfred ; la phrase le nomme (AP-64).
/// `working` : un sous-agent de son harnais travaille encore.
#[allow(clippy::too_many_arguments)]
pub(super) async fn speak_reply(state: &Arc<AppState>, generation: u64, conversation: &str, text: &str, started: i64, entrusts: bool, working: bool, from: Option<&str>, turn: Option<&str>) {
    // Pendant la conversation continue, rien d’autre ne signale une réponse qui se lit : Alfred dit qu’elle est là (AP-134).
    let quiet = entrusts || live_view::only_waits(text, working);
    let here = || crate::voice::api::spoken::signal(text).filter(|_| super::live_session::active() && !quiet);
    let Some(phrase) = spoken(conversation, started, text, None, entrusts, working).or_else(here) else { return };
    // La coquille a pu dire ce tour (AP-161).
    if !first_aloud(conversation, turn) {
        return;
    }
    let phrase = tell::named(from, &phrase);
    let voice = state.port::<dyn crate::voice::api::Speech>();
    let speaker = voice.replier(state, conversation, text, started);
    if let Err(error) = voice.say_in_turn(state, &phrase, true, &speaker).await {
        log::warn!("Réponse de la pastille non dite : {}", error.message);
        let failed = {
            let mut pill = pill();
            let still = pill.generation == generation && pill.dismissed != Some(generation);
            if still {
                pill.failed(generation, None, &error.message, Some(conversation.to_string()));
            }
            still
        };
        if failed {
            publish(state, false);
        }
    }
}
