//! Lancer le programme d’un harnais : le trouver, préparer sa commande, et dire ce qui a manqué.

use crate::kernel::error::{AppError, AppResult};

use super::adapters;
use super::api::Provider;

pub(super) use super::adapters::programs::{command, real, resolve_program};
pub(crate) use super::adapters::programs::search_path;

impl Provider {
    /// Programme du CLI : il porte le nom du harnais.
    pub(super) fn program(self) -> &'static str {
        self.id()
    }
}

pub(crate) fn missing(provider: Provider) -> AppError {
    AppError::new(format!(
        "{} n’est pas installé sur ce poste, ou introuvable dans le PATH.",
        provider.label()
    ))
}

pub(crate) fn checked_dir(path: &str) -> AppResult<&str> {
    if adapters::folders::is_folder(path) {
        Ok(path)
    } else {
        Err(AppError::new(format!("Le dossier de travail de l’agent est introuvable : {path}")))
    }
}

pub(super) fn unavailable() -> AppError {
    AppError::new("Le processus de l’agent n’est plus disponible.")
}

pub(super) fn not_launched(label: &str, error: std::io::Error) -> AppError {
    AppError::new(format!("Impossible de lancer {label} : {error}"))
}

impl From<adapters::process::Gone> for AppError {
    fn from(_: adapters::process::Gone) -> Self {
        unavailable()
    }
}
