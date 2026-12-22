//! Le tour en cours répond-il à un message de l’utilisateur ? Le fil d’Alfred reçoit aussi des comptes rendus, des
//! messages d’agents et des suivis. Ce n’est plus un garde-fou (retiré le 2026-12-22, `docs/garde-fous.md`) : seul
//! l’aiguilleur s’en sert, pour n’apprendre que des mots de l’utilisateur (AP-91).

#[cfg(test)]
use std::sync::Mutex;

use crate::state::AppState;

/// Débuts des identifiants de tour que pose la coquille pour un message qui n’est pas de l’utilisateur (`TASK_TURN`,
/// `MISSION_TURN`, `AUTOMATION_TURN` de `model.ts`, `extraId` de `delegation.ts`, `lateral.ts`, `watches.tsx`).
const AUTOMATIC: [&str; 6] = ["task:", "task-extra:", "mission-", "automation-", "lateral:", "watch:"];

/// Ce tour vient-il d’un message de l’utilisateur ? Un identifiant inconnu n’en est jamais la preuve.
pub fn is_users(turn: Option<&str>) -> bool {
    turn.is_some_and(|turn| !turn.is_empty() && !AUTOMATIC.iter().any(|start| turn.starts_with(start)))
}

/// Le tour en cours de cette conversation répond-il à un message de l’utilisateur ?
pub fn answers_user(state: &AppState, conversation: &str) -> bool {
    #[cfg(test)]
    if crate::agents::session::turn_of(state, conversation).is_none() {
        // Les tests n’ouvrent pas de session : sans tour donné, l’utilisateur parle.
        let turns = TEST_TURNS.lock().unwrap();
        return turns.iter().rev().find(|(known, _)| *known == conversation).is_none_or(|(_, turn)| is_users(Some(turn)));
    }
    is_users(crate::agents::session::turn_of(state, conversation).as_deref())
}

#[cfg(test)]
pub static TEST_TURNS: Mutex<Vec<(&'static str, &'static str)>> = Mutex::new(Vec::new());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_message_of_the_user_is_a_request() {
        for turn in ["8c9f2c1e-1b7e-4a5e-9d0a-000000000000", "pill-12"] {
            assert!(is_users(Some(turn)), "{turn}");
        }
        for turn in ["task:t1:1", "task-extra:t1:1", "mission-t1:1", "automation-r1", "lateral:m1", "watch:w1", ""] {
            assert!(!is_users(Some(turn)), "{turn}");
        }
        assert!(!is_users(None), "sans tour connu, personne n’a rien demandé");
    }
}
