//! L’image d’un agent : la télécharger, la vérifier, la lire et la ranger dans le dossier de sa fiche. Sans rien décider.

use std::path::Path;

use crate::kernel::error::AppResult;
use crate::platform::section_icons;

/// Taille au plus d’une image, en octets.
pub(in crate::agents) const MAX_BYTES: usize = section_icons::MAX_BYTES;

/// Une image vérifiée et nettoyée.
pub struct Picture {
    pub content: Vec<u8>,
    pub extension: &'static str,
    pub mime: &'static str,
}

pub(in crate::agents) async fn download(url: &str, https_only: bool) -> AppResult<Vec<u8>> {
    section_icons::download(url, https_only).await
}

/// Vérifie et nettoie une image reçue.
pub(in crate::agents) fn prepare(bytes: &[u8]) -> AppResult<Picture> {
    let (content, format) = section_icons::prepare(bytes)?;
    Ok(Picture { content, extension: format.extension(), mime: format.mime() })
}

/// Taille d’un fichier proposé comme image.
pub(in crate::agents) async fn offered_size(file: &str) -> std::io::Result<u64> {
    Ok(tokio::fs::metadata(file).await?.len())
}

pub(in crate::agents) async fn offered(file: &str) -> std::io::Result<Vec<u8>> {
    tokio::fs::read(file).await
}

/// Adresse `data:` de l’image rangée.
pub(in crate::agents) fn data_url(dir: &Path, name: &str) -> Result<String, String> {
    section_icons::data_url(dir, name)
}

pub(in crate::agents) fn kept_size(dir: &Path, name: &str) -> Option<u64> {
    Some(std::fs::metadata(dir.join(name)).ok()?.len())
}

pub(in crate::agents) fn kept(dir: &Path, name: &str) -> Option<Vec<u8>> {
    std::fs::read(dir.join(name)).ok()
}

/// L’image est rangée et c’est un fichier.
pub(in crate::agents) fn is_kept(dir: &Path, name: &str) -> bool {
    dir.join(name).is_file()
}

pub(in crate::agents) fn keep(dir: &Path, name: &str, content: &[u8]) -> AppResult<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join(name), content)?;
    Ok(())
}

pub(in crate::agents) fn erase(dir: &Path, name: &str) {
    let _ = std::fs::remove_file(dir.join(name));
}
