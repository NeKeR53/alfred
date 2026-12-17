//! Opérations de disque « au mieux » : nettoyage d’un fichier temporaire, d’une étape d’installation, d’un cache, ou
//! retour en arrière après un échec. Leur échec ne change pas le résultat de la commande, mais il n’est jamais muet :
//! un fichier déjà absent est normal, tout autre échec est noté au journal.
//!
//! Quand l’échec changerait ce que l’utilisateur voit (une suppression demandée, un fichier qui ferait foi ensuite),
//! ce module ne sert pas : l’erreur remonte, avec [`missing_ok`] pour tolérer seulement l’absence.

use std::io::{ErrorKind, Result};
use std::path::Path;

/// Un fichier ou un dossier déjà absent n’est pas un échec de sa suppression.
pub fn missing_ok(result: Result<()>) -> Result<()> {
    match result {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Lit un fichier facultatif : absent, `None` ; illisible, l’erreur.
pub fn read_if_exists(path: &Path) -> Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Supprime un fichier ; un échec autre que l’absence est noté au journal.
pub fn remove_file(path: &Path) {
    if let Err(error) = missing_ok(std::fs::remove_file(path)) {
        log::warn!("fichier non supprimé ({}) : {error}", path.display());
    }
}

/// [`remove_file`] sans bloquer le fil d’exécution.
pub async fn remove_file_async(path: &Path) {
    if let Err(error) = missing_ok(tokio::fs::remove_file(path).await) {
        log::warn!("fichier non supprimé ({}) : {error}", path.display());
    }
}

/// Supprime un dossier et son contenu ; un échec autre que l’absence est noté au journal.
pub fn remove_dir_all(path: &Path) {
    if let Err(error) = missing_ok(std::fs::remove_dir_all(path)) {
        log::warn!("dossier non supprimé ({}) : {error}", path.display());
    }
}

/// Supprime un dossier s’il est vide. Un dossier qui porte encore quelque chose est gardé sans bruit.
pub fn remove_empty_dir(path: &Path) {
    match missing_ok(std::fs::remove_dir(path)) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::DirectoryNotEmpty => {}
        Err(error) => log::warn!("dossier vide non supprimé ({}) : {error}", path.display()),
    }
}

/// Écrit un fichier dont l’absence ne casse rien (cache, journal, retour en arrière) ; un échec est noté au journal.
pub fn write(path: &Path, contents: impl AsRef<[u8]>) {
    if let Err(error) = std::fs::write(path, contents) {
        log::warn!("fichier non écrit ({}) : {error}", path.display());
    }
}

/// Crée un dossier dont l’absence ne casse rien ; un échec est noté au journal.
pub fn create_dir_all(path: &Path) {
    if let Err(error) = std::fs::create_dir_all(path) {
        log::warn!("dossier non créé ({}) : {error}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_is_not_a_failure_but_another_error_is() {
        let dir = tempfile::tempdir().unwrap();
        assert!(missing_ok(std::fs::remove_file(dir.path().join("absent"))).is_ok());
        // Un dossier n’est pas un fichier : l’erreur reste.
        assert!(missing_ok(std::fs::remove_file(dir.path())).is_err());
    }

    #[test]
    fn a_non_empty_dir_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let full = dir.path().join("plein");
        std::fs::create_dir_all(&full).unwrap();
        std::fs::write(full.join("a"), "a").unwrap();
        remove_empty_dir(&full);
        assert!(full.is_dir());
        std::fs::remove_file(full.join("a")).unwrap();
        remove_empty_dir(&full);
        assert!(!full.exists());
    }
}
