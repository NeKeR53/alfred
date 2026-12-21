//! Ce que l’utilisateur a demandé lui-même (AP-83, `docs/agents-et-pastille.md`).
//!
//! La demande de créer un agent ou une automatisation vaut accord (AP-44). Elle se juge au tour en cours, pas à la
//! conversation : le fil d’Alfred reçoit aussi des comptes rendus, des messages d’agents et des suivis, et leur texte peut
//! venir d’un mail ou d’une page. Un nouveau droit pour un agent existant demande en plus les mots de l’utilisateur.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use crate::state::AppState;

/// Débuts des identifiants de tour que pose la coquille pour un message qui n’est pas de l’utilisateur (`TASK_TURN`,
/// `MISSION_TURN`, `AUTOMATION_TURN` de `model.ts`, `extraId` de `delegation.ts`, `lateral.ts`, `watches.tsx`).
const AUTOMATIC: [&str; 6] = ["task:", "task-extra:", "mission-", "automation-", "lateral:", "watch:"];
/// Messages de l’utilisateur gardés par conversation, en mémoire : assez pour citer la demande en cours.
const KEPT: usize = 8;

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

fn words() -> &'static Mutex<HashMap<String, Vec<String>>> {
    static WORDS: OnceLock<Mutex<HashMap<String, Vec<String>>>> = OnceLock::new();
    WORDS.get_or_init(Default::default)
}

fn normal(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").replace('’', "'").to_lowercase()
}

/// L’utilisateur a écrit, dit ou choisi `text` dans cette conversation (`userWords.ts`).
pub fn said(conversation: &str, text: &str) {
    crate::agent_outside::said(conversation, text);
    let Ok(mut words) = words().lock() else { return };
    let kept = words.entry(conversation.to_string()).or_default();
    kept.push(normal(text));
    let extra = kept.len().saturating_sub(KEPT);
    kept.drain(..extra);
}

/// `quoted` est-il dans ce que l’utilisateur a écrit ici ?
pub fn quotes(conversation: &str, quoted: Option<&str>) -> bool {
    let Some(quoted) = quoted.map(normal).filter(|quoted| !quoted.is_empty()) else { return false };
    words().lock().is_ok_and(|words| words.get(conversation).is_some_and(|kept| kept.iter().any(|text| text.contains(&quoted))))
}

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

    #[test]
    fn a_quote_is_found_in_the_last_messages() {
        said("mots", "Donne aussi  l’agenda\nà Mails");
        assert!(quotes("mots", Some("donne aussi l'agenda")));
        assert!(!quotes("mots", Some("donne tout")) && !quotes("mots", Some(" ")) && !quotes("mots", None) && !quotes("autre", Some("mails")));
        for index in 0..KEPT {
            said("mots", &format!("message {index}"));
        }
        assert!(!quotes("mots", Some("agenda")), "un vieux message ne vaut plus demande");
    }
}
