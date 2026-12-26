//! La demande à voir (AP-150) : « montre-moi ce mail », dit ou écrit à l’instant. Le contenu que l’agent montre en réponse
//! s’ouvre en grand ; tout autre s’annonce.
//!
//! Alfred le sait par l’origine des appels, pas par ce que dit l’agent : les mots notés par la coquille
//! (`agents.mockupGate.said`), puis le message remis au harnais. Pareil pour Claude Code, Codex et OpenCode.

use std::time::{Duration, Instant};

use crate::state::AppState;

/// Au-delà, il est passé à autre chose : le contenu s’annonce.
const STILL_THERE: Duration = Duration::from_secs(2 * 60);

/// Débuts des messages qu’Alfred envoie lui-même à un agent (`src/features/agent/model.ts`, `watches.tsx`) : retour d’une
/// tâche, mission, passage d’automatisation, suivi, message d’un autre fil.
const NOT_HIS: &[&str] = &["task:", "task-extra:", "mission-", "worker-", "automation-", "watch:", "lateral:"];

/// Sa dernière demande, si elle demandait à voir. Toute autre la remplace.
#[derive(Debug, Clone)]
pub struct Request {
    conversation: String,
    at: Instant,
    /// Son message est chez l’agent, qui y travaille.
    answered: bool,
}

/// Il vient de dire `text` dans cette conversation.
pub fn spoke(state: &AppState, conversation: &str, text: &str) {
    if let Ok(mut last) = state.last_request.lock() {
        *last = super::contents::asks_to_see(text).then(|| Request { conversation: conversation.to_string(), at: Instant::now(), answered: false });
    }
}

/// Un message arrive chez l’agent de cette conversation. Une mission ou un passage prend le tour : ce qu’il montre n’est
/// plus la réponse à la demande.
pub fn delivered(state: &AppState, conversation: &str, message: Option<&str>) {
    let his = !message.is_some_and(|id| NOT_HIS.iter().any(|start| id.starts_with(start)));
    if let Ok(mut last) = state.last_request.lock() {
        if let Some(last) = last.as_mut().filter(|last| last.conversation == conversation) {
            last.answered = his;
        }
    }
}

/// L’agent de cette conversation répond-il à une demande à voir ? Une seule fois par demande.
pub fn take(state: &AppState, conversation: &str) -> bool {
    state.last_request.lock().is_ok_and(|mut last| {
        last.take_if(|last| last.answered && last.conversation == conversation && last.at.elapsed() < STILL_THERE).is_some()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clients::testing::test_state;

    #[tokio::test(flavor = "multi_thread")]
    async fn only_the_answer_to_a_request_to_see_is_direct() {
        let (state, _dir) = test_state();
        let asked = |words: &str, message: &str| {
            spoke(&state, "c1", words);
            delivered(&state, "c1", Some(message));
            take(&state, "c1")
        };
        assert!(!take(&state, "c1"), "personne n’a rien demandé");
        assert!(asked("Montre-moi le mail de Paul", "pill-r1") && !take(&state, "c1"), "une fois");
        assert!(!asked("Range mes mails", "7f1c"), "il n’a pas demandé à voir");
        for message in ["task:1:2", "mission-1:2", "worker-1", "automation-r1", "watch:3", "lateral:1"] {
            assert!(!asked("affiche le devis", message), "{message}");
        }
        // Sa demande attend derrière une réponse plus ancienne ; puis il parle d’autre chose.
        spoke(&state, "c1", "ouvre le devis");
        assert!(!take(&state, "c1") && !take(&state, "c2"));
        spoke(&state, "c2", "et la météo ?");
        delivered(&state, "c1", Some("pill-r2"));
        assert!(!take(&state, "c1"));
        // Deux minutes plus tard, il est passé à autre chose.
        spoke(&state, "c1", "montre");
        delivered(&state, "c1", Some("pill-r3"));
        state.last_request.lock().unwrap().as_mut().unwrap().at = Instant::now().checked_sub(STILL_THERE).unwrap();
        assert!(!take(&state, "c1"));
    }
}
