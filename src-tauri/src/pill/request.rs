//! La demande directe de l’utilisateur (AP-113) : ce qu’il vient de dire à la pastille ou dans une conversation. Un
//! contenu qui y répond s’ouvre en grand ; tout autre passe par une notification, avec « Ouvrir ».
//!
//! Alfred le sait par l’origine des appels, pas par ce que dit l’agent : les mots notés par la coquille
//! (`agents.mockupGate.said`), puis le message remis au harnais (`agents.send`, `agents.steer`). Pareil pour Claude Code,
//! Codex et OpenCode.

use std::time::{Duration, Instant};

use crate::state::AppState;

/// Au-delà, il est passé à autre chose : le contenu s’annonce.
pub(super) const STILL_THERE: Duration = Duration::from_secs(2 * 60);

/// Débuts des messages qu’Alfred envoie lui-même à un agent (`src/features/agent/model.ts`, `watches.tsx`) : retour d’une
/// tâche, mission, passage d’automatisation, suivi.
const NOT_HIS: &[&str] = &["task:", "task-extra:", "mission-", "worker-", "automation-", "watch:"];

/// La dernière demande de l’utilisateur, où qu’il l’ait faite. Une autre la remplace.
#[derive(Debug, Clone)]
pub struct Request {
    conversation: String,
    at: Instant,
    /// Son message est chez l’agent, qui y travaille.
    answered: bool,
}

/// Il vient de parler dans cette conversation.
pub fn spoke(state: &AppState, conversation: &str) {
    if let Ok(mut last) = state.last_request.lock() {
        *last = Some(Request { conversation: conversation.to_string(), at: Instant::now(), answered: false });
    }
}

/// Il demande autre chose, on ne sait pas encore à qui.
pub fn moved_on(state: &AppState) {
    if let Ok(mut last) = state.last_request.lock() {
        *last = None;
    }
}

/// Un message arrive chez l’agent de cette conversation. Une mission ou un passage prend le tour : ce qu’il montre
/// n’est plus la réponse à la demande.
pub fn delivered(state: &AppState, conversation: &str, message: Option<&str>) {
    let his = !message.is_some_and(|id| NOT_HIS.iter().any(|start| id.starts_with(start)));
    if let Ok(mut last) = state.last_request.lock() {
        if let Some(last) = last.as_mut().filter(|last| last.conversation == conversation) {
            last.answered = his;
        }
    }
}

/// L’agent de cette conversation répond-il à ce que l’utilisateur vient de demander ?
pub fn is_answered_by(state: &AppState, conversation: &str) -> bool {
    state
        .last_request
        .lock()
        .is_ok_and(|last| last.as_ref().is_some_and(|last| last.answered && last.conversation == conversation && last.at.elapsed() < STILL_THERE))
}

/// Pour les tests : l’utilisateur l’a demandé à l’instant.
#[cfg(test)]
pub fn asked(state: &AppState, conversation: &str) {
    spoke(state, conversation);
    delivered(state, conversation, None);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clients::testing::test_state;

    #[tokio::test(flavor = "multi_thread")]
    async fn only_the_answer_to_the_last_request_is_direct() {
        let (state, _dir) = test_state();
        assert!(!is_answered_by(&state, "c1"), "personne n’a rien demandé");
        spoke(&state, "c1");
        assert!(!is_answered_by(&state, "c1"), "sa demande attend derrière une réponse plus ancienne");
        delivered(&state, "c1", Some("7f1c"));
        assert!(is_answered_by(&state, "c1") && !is_answered_by(&state, "c2"));
        delivered(&state, "c2", Some("mission-1:2"));
        assert!(is_answered_by(&state, "c1"), "le travail d’un autre fil ne change rien");
        // Chaque message d’Alfred prend le tour : son contenu s’annonce.
        for message in ["task:1:2", "task-extra:1:2", "mission-1:2", "worker-1", "automation-r1", "watch:3"] {
            asked(&state, "c1");
            delivered(&state, "c1", Some(message));
            assert!(!is_answered_by(&state, "c1"), "{message}");
        }
        // La pastille : la demande de l’utilisateur.
        spoke(&state, "c1");
        delivered(&state, "c1", Some("pill-r1"));
        assert!(is_answered_by(&state, "c1"));
        // Il a parlé d’autre chose entre-temps.
        spoke(&state, "c2");
        assert!(!is_answered_by(&state, "c1"));
        asked(&state, "c1");
        moved_on(&state);
        assert!(!is_answered_by(&state, "c1"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_answer_that_comes_long_after_is_no_longer_direct() {
        let (state, _dir) = test_state();
        asked(&state, "c1");
        state.last_request.lock().unwrap().as_mut().unwrap().at = Instant::now().checked_sub(STILL_THERE).unwrap();
        assert!(!is_answered_by(&state, "c1"));
    }
}
