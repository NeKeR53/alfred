//! La demande à voir (AP-150) : « montre-moi ce mail », dit ou écrit à l’instant. Le contenu que l’agent montre en réponse
//! s’ouvre en grand ; tout autre s’annonce. « Lance », « relance », « démarre » lancent un contenu raconté (AP-170), et
//! `openNow` dit que l’agent a compris la même demande sous d’autres mots : il ne vaut que pour sa demande.
//!
//! Alfred le sait par l’origine des appels, pas par ce que dit l’agent : les mots notés par la coquille
//! (`agents.mockupGate.said`), puis le message remis au harnais. Pareil pour Claude Code, Codex et OpenCode.

use std::time::{Duration, Instant};

use crate::kernel::state::AppState;

/// Au-delà, il est passé à autre chose : le contenu s’annonce.
const STILL_THERE: Duration = Duration::from_secs(2 * 60);

/// `openNow` : l’agent dit avoir compris une demande de lancer. Le travail peut être plus long.
const STILL_WORKING: Duration = Duration::from_secs(10 * 60);
/// « Prépare-la et lance-la », confié à un autre agent : son retour arrive bien après.
const PREPARED: Duration = Duration::from_secs(30 * 60);

/// Débuts des messages qu’Alfred envoie lui-même à un agent (`src/features/agent/model.ts`, `watches.tsx`) : retour d’une
/// tâche, mission, passage d’automatisation, suivi, message d’un autre fil.
pub(super) const NOT_HIS: &[&str] = &["task:", "task-extra:", "mission-", "worker-", "automation-", "watch:", "lateral:"];

/// Ce que vaut sa demande.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    /// À voir : s’ouvre si rien n’occupe l’écran.
    See,
    /// À lancer : passe devant un plein écran, une réunion ou ce qu’il lisait. Il vient de le demander.
    Launch,
}

/// Sa dernière demande. Toute autre la remplace.
#[derive(Debug, Clone)]
pub struct Request {
    sees: bool,
    starts: bool,
    conversation: String,
    at: Instant,
    /// Son message est chez l’agent, qui y travaille.
    answered: bool,
}

/// Sa dernière demande à voir, dans cette instance d’Alfred.
type Last = std::sync::Mutex<Option<Request>>;

/// Sa dernière demande disait de l’entendre.
fn aloud() -> std::sync::MutexGuard<'static, Option<(String, Instant)>> {
    static ALOUD: std::sync::Mutex<Option<(String, Instant)>> = std::sync::Mutex::new(None);
    ALOUD.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// « Raconte-la à voix haute », « présente-la » : des mots au milieu d’une demande.
fn asks_aloud(text: &str) -> bool {
    let said = format!(" {} ", super::consent::plain(text).join(" "));
    ["voix haute", "raconte", "presente la", "presente le", "presente moi", "out loud", "aloud", "laut vor", "voz alta", "ad alta voce"].iter().any(|asks| said.contains(&format!(" {asks} ")))
}

/// Le récit de cette conversation a été demandé à voix haute, il y a peu.
pub(super) fn asked_aloud(conversation: &str) -> bool {
    aloud().as_ref().is_some_and(|(asked, at)| asked == conversation && at.elapsed() < STILL_WORKING)
}

/// Il vient de dire `text` dans cette conversation.
pub fn spoke(state: &AppState, conversation: &str, text: &str) {
    *aloud() = asks_aloud(text).then(|| (conversation.to_string(), Instant::now()));
    let last = state.part::<Last>();
    if let Ok(mut last) = last.lock() {
        let (sees, starts) = (super::contents::asks_to_see(text), super::contents::asks_to_start(text));
        *last = Some(Request { sees, starts, conversation: conversation.to_string(), at: Instant::now(), answered: false });
    };
}

/// Un message arrive chez l’agent de cette conversation. Une mission ou un passage prend le tour : ce qu’il montre n’est
/// plus la réponse à la demande.
pub fn delivered(state: &AppState, conversation: &str, message: Option<&str>) {
    let his = !message.is_some_and(|id| NOT_HIS.iter().any(|start| id.starts_with(start)));
    let last = state.part::<Last>();
    if let Ok(mut last) = last.lock() {
        if let Some(last) = last.as_mut().filter(|last| last.conversation == conversation) {
            last.answered = his;
        }
    };
}

/// L’agent de cette conversation répond-il à une demande de voir ou de lancer ? Une seule fois par demande. `told` : le
/// contenu se raconte ; `now` : l’agent a mis `openNow`.
pub fn take(state: &AppState, conversation: &str, told: bool, now: bool) -> Option<Asked> {
    let last = state.part::<Last>();
    let mut last = last.lock().ok()?;
    let known = last.as_ref().filter(|last| last.conversation == conversation)?;
    let since = known.at.elapsed();
    // « Ouvre la présentation » la lance aussi.
    let starts = (known.starts || known.sees) && told;
    let asked = known.answered && since < STILL_THERE && (known.sees || starts);
    let understood = now && (known.answered && since < STILL_WORKING || (known.sees || known.starts) && since < PREPARED);
    if !asked && !understood {
        return None;
    }
    *last = None;
    Some(if understood || starts { Asked::Launch } else { Asked::See })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::clients::testing::test_state;

    #[tokio::test(flavor = "multi_thread")]
    async fn only_the_answer_to_a_request_to_see_is_direct() {
        let (state, _dir) = test_state();
        let asked = |words: &str, message: &str| {
            spoke(&state, "c1", words);
            delivered(&state, "c1", Some(message));
            take(&state, "c1", false, false).is_some()
        };
        let take = |state: &AppState, conversation: &str| take(state, conversation, false, false).is_some();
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
        state.part::<Last>().lock().unwrap().as_mut().unwrap().at = Instant::now().checked_sub(STILL_THERE).unwrap();
        assert!(!take(&state, "c1"));
    }

    /// AP-170 : « Relance la présentation » l’ouvre ; « relance le build » n’ouvre rien.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_presentation_he_asks_to_start_is_launched() {
        let (state, _dir) = test_state();
        let asked = |words: &str, message: &str, told: bool, now: bool| {
            spoke(&state, "c1", words);
            delivered(&state, "c1", Some(message));
            take(&state, "c1", told, now)
        };
        for words in ["Ouvre la présentation", "Relance la présentation avec ma voix", "Relance la présentation avec ma voix. Go, fais-le.", "Relance", "lance-la", "Démarre la présentation", "start it again", "starte die Präsentation", "lanza la presentación", "avvia la presentazione"] {
            assert_eq!(asked(words, "pill-1", true, false), Some(Asked::Launch), "{words}");
        }
        assert_eq!(asked("Relance le build", "pill-1", false, false), None, "le contenu ne se raconte pas");
        assert_eq!(asked("Ne la lance pas", "pill-1", true, false), None);
        assert_eq!(asked("Montre-moi le mail", "pill-1", false, false), Some(Asked::See));
        // D’autres mots : l’agent le dit par `openNow`, pour sa demande seulement.
        assert_eq!(asked("Vas-y, on y va", "pill-1", true, false), None);
        assert_eq!(asked("Vas-y, on y va", "pill-1", true, true), Some(Asked::Launch));
        assert_eq!(asked("Range mes mails", "automation-r1", true, true), None, "un passage s’annonce toujours");
        // « Prépare-la et lance-la », confié : le retour de la tâche la lance.
        assert_eq!(asked("Prépare la présentation et lance-la", "task:1", true, true), Some(Asked::Launch));
        assert_eq!(take(&state, "c1", true, true), None, "une fois");
    }
}
