//! Les cartes d’accord qu’Alfred pose lui-même, hors de celles du harnais, et l’attente de leur réponse.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use super::registry::entry_of;
use super::Sink;
use super::super::event::HarnessEvent;
use crate::kernel::state::AppState;

/// Cartes d’accord posées par Alfred (et non par le harnais), en attente de la réponse de l’utilisateur.
pub(super) fn own_approvals() -> &'static Mutex<HashMap<String, tokio::sync::oneshot::Sender<String>>> {
    static PENDING: OnceLock<Mutex<HashMap<String, tokio::sync::oneshot::Sender<String>>>> = OnceLock::new();
    PENDING.get_or_init(Default::default)
}

/// Préfixe des cartes posées par Alfred.
pub(super) const OWN_APPROVAL: &str = "alfred-";

/// Une carte d’accord posée : elle se ferme partout (conversation, pastille) quand l’attente finit, même coupée. Le
/// harnais tue une commande trop longue (10 s par défaut chez Codex) : sans cela, sa carte restait, et « Autoriser »
/// ne menait plus à rien.
struct Card<'a> {
    state: &'a AppState,
    id: String,
    sink: Option<Sink>,
}

impl Drop for Card<'_> {
    fn drop(&mut self) {
        if let Ok(mut pending) = own_approvals().lock() {
            pending.remove(&self.id);
        }
        self.state.port::<dyn crate::kernel::contracts::user::Attention>().consent_closed(self.state, &self.id);
        if let Some(sink) = &self.sink {
            sink.emit(HarnessEvent::ApprovalClosed { id: self.id.clone() });
        }
    }
}

/// Réponse de `code_mode::TEST_ANSWERS` qui laisse la carte attendre [`answer_own`], sous l’identifiant
/// `alfred-essai-<conversation>`.
#[cfg(test)]
pub const TEST_WAITS: &str = "attend";

/// Pose une carte d’accord dans le tour en cours de la conversation et attend le choix de l’utilisateur (l’identifiant
/// de l’option), au plus `wait`. `None` : aucune session ouverte pour cette conversation, ou pas de réponse à temps.
/// `pill_after` : passé ce délai, la carte va aussi dans la pastille, même si Alfred est devant l’utilisateur ; elle y
/// survit à la fin du tour, qui retire celle de la conversation.
/// Dans les tests, la réponse vient de `code_mode::TEST_ANSWERS`, sans carte.
pub async fn ask_in_conversation(
    state: &AppState,
    conversation: &str,
    title: &str,
    detail: &str,
    options: Vec<super::super::event::ApprovalOption>,
    wait: std::time::Duration,
    pill_after: Option<std::time::Duration>,
) -> Option<String> {
    #[cfg(test)]
    let waits = {
        let answer = crate::skills::api::TEST_ANSWERS
            .lock()
            .ok()
            .and_then(|answers| answers.iter().find(|(asked, _)| *asked == conversation).map(|(_, answer)| answer.to_string()));
        match answer {
            Some(answer) if answer != TEST_WAITS => return Some(answer),
            answer => answer.is_some(),
        }
    };
    #[cfg(not(test))]
    let waits = false;
    let sink = entry_of(state, conversation).map(|entry| entry.sink.clone());
    if sink.is_none() && !waits {
        return None;
    }
    let id = if waits { format!("{OWN_APPROVAL}essai-{conversation}") } else { format!("{OWN_APPROVAL}{}", uuid::Uuid::new_v4().simple()) };
    let (sender, receiver) = tokio::sync::oneshot::channel();
    own_approvals().lock().ok()?.insert(id.clone(), sender);
    let card = Card { state, id, sink };
    // L’utilisateur n’est peut-être pas dans Alfred : la carte est doublée dans la pastille (AP-5).
    let choices: Vec<_> = options.iter().map(|option| crate::kernel::contracts::user::ConsentOption { id: &option.id, label: &option.label, kind: option.kind }).collect();
    let mirror = |always: bool| {
        state.port::<dyn crate::kernel::contracts::user::Attention>().ask_consent(state, crate::kernel::contracts::user::Consent { conversation, id: &card.id, title, detail, options: &choices }, always)
    };
    let in_pill = mirror(false);
    if let Some(sink) = &card.sink {
        sink.emit(HarnessEvent::Approval {
            request: super::super::event::ApprovalRequest { id: card.id.clone(), title: title.into(), detail: Some(detail.into()), options: options.clone(), in_pill },
        });
    }
    // Un script qui attend cette carte garde ses 60 s de calcul.
    let _pause = state.port::<dyn crate::skills::api::CodeMode>().pause(wait);
    let started = std::time::Instant::now();
    let mut receiver = receiver;
    if let Some(after) = pill_after.filter(|after| *after < wait) {
        if let Ok(answer) = tokio::time::timeout(after, &mut receiver).await {
            return answer.ok();
        }
        mirror(true);
    }
    tokio::time::timeout(wait.saturating_sub(started.elapsed()), receiver).await.ok().and_then(Result::ok)
}

/// Réponse attendue à une carte posée par Alfred hors d’une conversation (étape « Demander à l’utilisateur » d’une
/// automatisation, A-30) ; même registre que les cartes d’accord, rempli par `answer_own`. Inscrite avant que la carte
/// ne se montre, pour qu’une réponse rapide ne se perde pas ; retirée du registre quand elle tombe.
pub struct OwnWait {
    id: String,
    receiver: Option<tokio::sync::oneshot::Receiver<String>>,
}

impl OwnWait {
    /// La réponse, au plus `wait` ; rien au-delà.
    pub async fn answer(mut self, wait: std::time::Duration) -> Option<String> {
        let receiver = self.receiver.take()?;
        tokio::time::timeout(wait, receiver).await.ok().and_then(Result::ok)
    }
}

impl Drop for OwnWait {
    fn drop(&mut self) {
        if let Ok(mut pending) = own_approvals().lock() {
            pending.remove(&self.id);
        }
    }
}

/// Inscrit l’attente de la réponse à la carte `id`.
pub fn expect_own(id: &str) -> Option<OwnWait> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    own_approvals().lock().ok()?.insert(id.to_string(), sender);
    Some(OwnWait { id: id.to_string(), receiver: Some(receiver) })
}

/// Répond à une carte d’accord d’Alfred depuis ailleurs que la conversation (la pastille, AP-5).
pub fn answer_own(approval: &str, option: &str) {
    let sender = own_approvals().lock().ok().and_then(|mut pending| pending.remove(approval));
    if let Some(sender) = sender {
        let _ = sender.send(option.to_string());
    }
}

/// La carte `approval` attend-elle sa réponse ? Pour les essais.
#[cfg(test)]
pub fn own_waits(approval: &str) -> bool {
    own_approvals().lock().is_ok_and(|pending| pending.contains_key(approval))
}
