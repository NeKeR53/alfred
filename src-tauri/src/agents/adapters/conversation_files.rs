//! Les fichiers d’une conversation et ceux qu’un agent cite : disque, ouverture par le système. Sans rien décider.

use std::path::{Path, PathBuf};

use crate::kernel::error::AppResult;

/// Ce que le disque dit d’un chemin.
pub(in crate::agents) struct Found {
    pub folder: bool,
    pub file: bool,
    pub size: u64,
}

pub(in crate::agents) fn found(path: &Path) -> std::io::Result<Found> {
    let metadata = std::fs::metadata(path)?;
    Ok(Found { folder: metadata.is_dir(), file: metadata.is_file(), size: metadata.len() })
}

pub(in crate::agents) fn create_dir(dir: &Path) -> AppResult<()> {
    std::fs::create_dir_all(dir)?;
    Ok(())
}

/// Le premier chemin libre parmi ceux de `candidate`, qui les numérote à partir de 0.
pub(in crate::agents) fn free_path(candidate: impl Fn(u64) -> PathBuf) -> PathBuf {
    (0..).map(&candidate).find(|path| !path.exists()).unwrap_or_else(|| candidate(0))
}

pub(in crate::agents) fn write(path: &Path, bytes: &[u8]) -> AppResult<()> {
    std::fs::write(path, bytes)?;
    Ok(())
}

pub(in crate::agents) fn contents(path: &Path) -> AppResult<Vec<u8>> {
    Ok(std::fs::read(path)?)
}

pub(in crate::agents) fn is_folder(path: &Path) -> bool {
    path.is_dir()
}

/// Ouvre le fichier avec le système, ou le montre dans son dossier (`reveal`).
pub(in crate::agents) fn open_with_system(path: &Path, reveal: bool) -> AppResult<()> {
    crate::platform::host_open::open_with_system(path, reveal)
}

pub(in crate::agents) async fn open_link(url: &str) -> AppResult<()> {
    crate::platform::links::open(url).await
}

/// Efface le dossier des échanges d’une conversation supprimée ; un échec est noté au journal.
pub(in crate::agents) fn erase_dir(dir: &Path) {
    crate::kernel::adapters::best_effort::remove_dir_all(dir);
}
