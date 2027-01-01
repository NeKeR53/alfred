//! Ce que la pastille montre en dehors de la question : l’étape, l’accord qu’on retient, le oui qui prend effet.

use super::meeting_view;
use serde::Serialize;

use super::{subject, Report};

/// Ce que montre la pastille, en dehors de la question.
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Phase {
    #[default]
    Closed,
    Listening,
    /// Saisie au clavier ; `change` : la modification d’un élément montré (question, élément).
    Typing {
        #[serde(skip_serializing_if = "Option::is_none")]
        change: Option<(String, String)>,
    },
    Thinking,
    Reply {
        text: String,
        /// Ce qui la relie à sa demande (AP-143).
        #[serde(flatten)]
        reminder: Option<subject::Reminder>,
    },
    /// Une nouvelle, dite en une phrase ; puis elle attend dans la pile (AP-130).
    Report {
        #[serde(flatten)]
        report: Report,
    },
    Failed {
        message: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        conversation: Option<String>,
    },
    /// Répondre en réunion (AP-13) : recherche, carte question et réponse, voix, fait ou panne.
    Meeting {
        #[serde(flatten)]
        view: meeting_view::View,
    },
    /// Accord donné ; `undo` tant que l’action peut encore être retenue.
    Confirmed {
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        undo: Option<Undo>,
    },
}

impl Phase {
    /// Le contenu qu’annonce ce message.
    pub(super) fn content(&self) -> Option<&str> {
        match self {
            Phase::Report { report } => report.content.as_deref(),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Undo {
    pub id: String,
    pub expires_at: i64,
    /// Le geste se joue quand l’action est faite, pas maintenant.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub waits: bool,
}

/// Le oui donné à cette question a pris effet (AP-104).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Done {
    /// La question : la page joue le geste sur son objet.
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}
