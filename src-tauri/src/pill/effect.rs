//! Ce qu’un changement d’état demande de faire hors du verrou.

use super::voice_naming;
use super::order;
use super::answer;
use serde_json::Value;

use super::{prepared, questions, Answer, Question};

/// Ce qu’il reste à faire hors du verrou après un changement.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    None,
    /// Dire un texte à l’agent de cette conversation ; `question` : la question à retirer si l’envoi réussit.
    Send { conversation: Option<String>, text: String, question: Option<String>, contexts: Vec<Value>, said: answer::Said },
    /// Répondre à une carte d’accord d’Alfred.
    Approval { id: String, option: String },
    /// Lancer l’action que l’agent a préparée pour cette réponse (AP-111).
    Run { question: Box<Question>, answer: Answer, contexts: Vec<Value> },
    /// La réponse à une question d’Alfred sur une voix de la réunion : il agit, sans agent (AP-114).
    Own(voice_naming::Step),
    /// Laisser courir le délai d’« Annuler ».
    Delay { id: String },
    /// Ouvrir une conversation dans la fenêtre principale. Vide : celle de la pastille.
    Open { conversation: String },
    /// « Ouvre Alfred » : la fenêtre principale vient devant, sur sa page.
    Reveal,
    /// Ce qu’un ordre d’affichage fait hors de la pastille (AP-171) : voix, écoute.
    Order(order::Order),
    /// L’utilisateur a fermé la question sans répondre : l’agent l’apprend, sans rien montrer (AP-130).
    Closed { conversation: String, text: String },
}

/// La réponse part : l’action préparée se lance, sinon l’agent s’en charge.
pub(super) fn leaves(question: Question, answer: Answer) -> Effect {
    let contexts = questions::shown_context(&question, &answer);
    if prepared::of(&question, &answer).is_some() {
        return Effect::Run { question: Box::new(question), answer, contexts };
    }
    Effect::Send {
        conversation: Some(question.conversation.clone()),
        text: questions::answer_text(&question, &answer),
        question: Some(question.id.clone()),
        contexts,
        said: questions::said(&question, &answer),
    }
}

/// Faire un effet, depuis un fichier d’en dessous des effets : la fonction lui est passée.
pub(super) type Run = for<'a> fn(&'a std::sync::Arc<crate::kernel::state::AppState>, Effect) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>>;

/// Ce que les fenêtres rappellent à la publication, d’en dessous d’elle : les fonctions leur sont passées.
#[derive(Clone, Copy)]
pub(super) struct Hooks {
    /// Le pointeur attend sur l’icône, ou l’a quittée.
    pub(super) hovered: fn(bool),
    /// La grande vue n’a rien montré.
    pub(super) failed: fn(&'static str, &str),
}
