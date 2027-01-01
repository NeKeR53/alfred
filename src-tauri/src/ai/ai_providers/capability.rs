//! Les capacités d’IA : leurs noms, où leur choix est rangé, et le modèle local qui en sert une.

use std::sync::Arc;

use crate::ai::api::{Capability, LocalEngine};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

impl Capability {
    pub const ALL: [Capability; 8] = [
        Capability::Embeddings,
        Capability::Transcription,
        Capability::Speech,
        Capability::Diarization,
        Capability::Ocr,
        Capability::Vision,
        Capability::Llm,
        Capability::Decisions,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Capability::Embeddings => "embeddings",
            Capability::Transcription => "transcription",
            Capability::Speech => "speech",
            Capability::Diarization => "diarization",
            Capability::Ocr => "ocr",
            Capability::Vision => "vision",
            Capability::Llm => "llm",
            Capability::Decisions => "decisions",
        }
    }

    pub fn parse(id: &str) -> AppResult<Self> {
        Self::ALL.into_iter().find(|capability| capability.id() == id).ok_or_else(|| {
            let known = Self::ALL.map(Capability::id).join(", ");
            AppError::new(format!("Capacité « {id} » inconnue ({known})."))
        })
    }

    /// Nom montré à l’utilisateur.
    pub fn label(self) -> &'static str {
        match self {
            Capability::Embeddings => crate::kernel::i18n::fr("Recherche par le sens"),
            Capability::Transcription => crate::kernel::i18n::fr("Transcription de la parole"),
            Capability::Speech => crate::kernel::i18n::fr("Voix d’Alfred"),
            Capability::Diarization => crate::kernel::i18n::fr("Reconnaissance des locuteurs"),
            Capability::Ocr => crate::kernel::i18n::fr("Lecture du texte des images"),
            Capability::Vision => crate::kernel::i18n::fr("Compréhension des images"),
            Capability::Llm => crate::kernel::i18n::fr("Modèle de langage"),
            Capability::Decisions => "Décisions",
        }
    }

    /// Alfred a un modèle local pour cette capacité.
    pub fn has_local(self) -> bool {
        !matches!(self, Capability::Llm)
    }

    pub(super) fn setting(self) -> String {
        format!("ai.provider.{}", self.id())
    }

    pub(super) fn secret(self) -> String {
        format!("ai-provider-{}", self.id())
    }
}

/// Le domaine dont un modèle de cet ordinateur sert `capability` ; `None` : les décisions, le modèle de langage.
pub(crate) fn local_engine(state: &AppState, capability: Capability) -> Option<Arc<dyn LocalEngine>> {
    state.ports.all::<dyn LocalEngine>().into_iter().find(|engine| engine.capabilities().contains(&capability))
}
