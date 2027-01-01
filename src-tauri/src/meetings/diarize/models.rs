//! Les modèles de la séparation des voix, le moteur qui les lit, et ce qui se dit quand ils manquent.

use crate::ai::api::ModelSpec;
use crate::kernel::error::AppError;

pub const SEGMENTATION: ModelSpec = ModelSpec {
    repo: "onnx-community/pyannote-segmentation-3.0",
    legacy_dir: "",
    legacy_revision: "733a93b6473d019a773298e08cefa686894b1854",
    files: &["onnx/model.onnx"],
};

pub const EMBEDDING: ModelSpec = ModelSpec {
    repo: "hbredin/wespeaker-voxceleb-resnet34-LM",
    legacy_dir: "",
    legacy_revision: "0ae88dcaf48cacdf741275d6d1a8101f45eee220",
    files: &["speaker-embedding.onnx"],
};

pub(super) const EMBEDDING_BYTES: u64 = 26_530_309;

pub const VOICES: ModelSpec = ModelSpec {
    repo: "handy-computer/Nemotron-3-Diarization-gguf",
    legacy_dir: "",
    legacy_revision: "dfb4385f5adcd8a108821404b787dbf3835b4590",
    files: &["Nemotron-3-Diarization-Q8_0.gguf"],
};

pub const VOICES_BYTES: u64 = 108_664_384;

pub(super) const DOWNLOAD_BYTES: u64 = VOICES_BYTES + EMBEDDING_BYTES;

pub const MODEL: &str = "Nemotron-3-Diarization et WeSpeaker ResNet34";

pub const MODEL_SIZE_MB: u64 = DOWNLOAD_BYTES / (1024 * 1024);

pub const EVENT: &str = "meetings:diarization-model";

pub const WORKER_FLAG: &str = "--diarize-worker";

pub(super) fn model_error(error: impl std::fmt::Display) -> AppError {
    AppError::new(format!("Séparation des voix : {error}"))
}

pub fn missing_model() -> AppError {
    AppError::new(format!(
        "La séparation des voix n’est pas installée : téléchargez son modèle ({MODEL_SIZE_MB} Mo) depuis la page Réunions."
    ))
}

/// Qui sépare les voix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Engine {
    /// Nemotron-3-Diarization ([`listen`]).
    Voices,
    /// La méthode d’avant : des fenêtres de 10 s, puis un regroupement.
    Windows,
}

impl Engine {
    pub(super) fn spec(self) -> &'static ModelSpec {
        match self {
            Engine::Voices => &VOICES,
            Engine::Windows => &SEGMENTATION,
        }
    }

    pub(super) fn flag(self) -> &'static str {
        match self {
            Engine::Voices => "voices",
            Engine::Windows => "windows",
        }
    }
}
