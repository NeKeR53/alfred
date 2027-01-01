//! Le modèle des décisions locales : d’où il vient, ce qu’il pèse, et comment une de ses pannes se dit.

use crate::ai::model_files::ModelSpec;
use crate::kernel::error::AppError;

pub(super) const MODEL: &str = "convaiinnovations/laya-multilingual";

pub(super) const MODEL_DIR: &str = "laya-multilingual";

/// Le modèle, à la dernière révision annoncée par la source (voir `model_files`).
pub(super) const SPEC: ModelSpec = ModelSpec {
    repo: MODEL,
    legacy_dir: MODEL_DIR,
    // Révision que figeaient les versions précédentes d’Alfred (celle du Laya déjà téléchargé dans l’ancien dossier).
    legacy_revision: "92d22143468d8af669dc1a5a0480a2b21b4fe56e",
    files: &["encoder/config.json", "rl_agent_config.json", "tokenizer/tokenizer.json", "model.safetensors"],
};

/// Taille annoncée à l’utilisateur avant le téléchargement, en Mo de 1 024 Ko comme le reste des Réglages
/// (678 201 112 octets en tout).
pub const MODEL_SIZE_MB: u64 = 647;

pub(super) const MODEL_BYTES: u64 = 678_201_112;

pub(super) fn model_error(error: impl std::fmt::Display) -> AppError {
    AppError::new(format!("Modèle de décision : {error}"))
}
