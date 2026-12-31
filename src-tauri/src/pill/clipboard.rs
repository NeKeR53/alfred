//! Le presse-papiers, depuis une carte (AP-130) ou la grande vue (AP-124). Il passe par le cœur : la fenêtre n’a pas le
//! clavier, le navigateur refuserait. Une copie peut attendre une autre application : hors du fil principal.

use std::path::Path;

use super::adapters::{clipboard, shown_files};
use crate::kernel::error::{AppError, AppResult};

pub fn copy_text(text: &str) -> AppResult<()> {
    clipboard::put_text(text).map_err(refused)
}

/// Ces fichiers se collent dans un dossier, un mail, une conversation.
pub fn copy_files<P: AsRef<Path>>(paths: &[P]) -> AppResult<()> {
    // Un fichier parti depuis : le dire, au lieu de coller du vide.
    if let Some(gone) = paths.iter().find(|path| !shown_files::present(path.as_ref())) {
        return Err(AppError::new(format!("Fichier introuvable : {}", gone.as_ref().display())));
    }
    clipboard::put_files(paths).map_err(refused)
}

fn refused(error: String) -> AppError {
    AppError::new(format!("Copie impossible : {error}"))
}
