//! Un geste mal compris : ce qui reste à apprendre.




use super::gestures::{Screen};
use super::questions::{Question};


use crate::ai::api::{Gesture, Source};

/// Des mots que Laya n’a pas compris, partis à l’agent avec ce qui était affiché.
#[derive(Debug, Clone)]
pub struct Unclear {
    pub(super) screen: Screen,
    pub(super) text: String,
    /// Dits devant une vieille question : une nouvelle demande, sauf si l’agent y lit une réponse (AP-117).
    pub(super) behind: bool,
    /// Vieille question : l’agent qui traite ces mots.
    pub(super) carrier: Option<String>,
}

/// Ce que le fil d’Alfred montre d’un geste de Laya, noté dans le journal de l’aiguilleur (AP-120).
#[derive(Debug, Clone, PartialEq)]
pub enum Noted {
    /// Elle l’a fait, pour ces mots, devant une question de cette conversation.
    Made { id: String, at: i64, text: String, gesture: Gesture, conversation: String },
    /// L’utilisateur l’a repris.
    TakenBack(String),
}

/// Le dernier geste fait par Laya, tant qu’il peut être corrigé.
#[derive(Debug, Clone)]
pub struct Made {
    /// Sa ligne dans le journal.
    pub(super) id: String,
    pub(super) question: Question,
    pub(super) text: String,
    pub(super) gesture: Gesture,
    pub(super) at: std::time::Instant,
}

impl Unclear {
    pub(super) fn is_for(&self, question: &str) -> bool {
        self.screen.question.id == question
    }
}

impl Made {
    pub(super) fn conversation(&self) -> String {
        self.question.conversation.clone()
    }

    /// Ce que lit l’agent quand l’utilisateur corrige un geste déjà fait.
    pub(super) fn complaint(&self, words: &str) -> String {
        format!(
            "À propos de ta question dans la pastille (« {} ») : Alfred a lu « {} » comme « {} » et l’a fait. L’utilisateur corrige : « {words} ». Vois ce qui est déjà parti, répare si c’est possible, et dis-le en une phrase.",
            self.question.question,
            self.text,
            self.gesture.id()
        )
    }
}

/// Une phrase de l’utilisateur et le geste qu’elle voulait.
#[derive(Debug, Clone, PartialEq)]
pub struct Lesson {
    pub text: String,
    pub gesture: Gesture,
    pub source: Source,
}
