//! Ce que la pastille montre d’une réponse préparée en réunion, et sa fin.






use serde::Serialize;







/// Ce que montre la pastille.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    /// « Je cherche… ».
    Searching,
    /// La question et la réponse, avec « Dire » et « Annuler ».
    Ready,
    /// Alfred parle dans la réunion.
    Speaking,
    /// C’est dit.
    Done,
    /// Rien à proposer : pourquoi.
    Failed,
}

/// L’état montré par la pastille (phase `meeting`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub stage: Option<Stage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub question: Option<String>,
    /// La réponse telle qu’elle sera dite (annonce comprise).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    /// Panne ou refus, montré sous la carte : le texte reste lisible.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Conversation où lire la réponse de l’agent (« Ouvrir »).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conversation: Option<String>,
}

impl View {
    pub(super) fn stage(stage: Stage) -> Self {
        Self { stage: Some(stage), ..Self::default() }
    }

    pub(super) fn failed(message: impl Into<String>, conversation: Option<String>) -> Self {
        Self { stage: Some(Stage::Failed), message: Some(message.into()), conversation, ..Self::default() }
    }
}

/// Comment le parcours a fini.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// Échap, raccourci, « Annuler ».
    Cancelled,
    /// La réponse a été dite dans la réunion.
    Said,
    /// Carte laissée sans réponse.
    Expired,
    /// Rien à proposer (pas de réunion, agent muet…) : dit dans la pastille.
    Failed(String),
}

/// Le geste de l’utilisateur sur la carte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Say,
    Cancel,
}
