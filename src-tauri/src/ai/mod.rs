//! Capacités d’IA et décisions locales : services, modèles téléchargés, apprentissage.

mod adapters;
pub(crate) mod ai_local;
pub(crate) mod ai_providers;
pub(crate) mod ai_secret;
pub(crate) mod decisions;
pub(crate) mod learned;
pub(crate) mod model_files;
mod wanted;

pub mod api;
pub mod provide;
