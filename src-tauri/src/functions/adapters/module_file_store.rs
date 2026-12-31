//! Les fichiers d’un module sur le disque : un dossier par fichier, son contenu et `meta.json`.

use std::path::Path;

use crate::functions::api::FileInfo;
use crate::kernel::error::AppResult;

const META: &str = "meta.json";

/// Le fichier de ce dossier est posé : ses métadonnées sont là.
pub(in crate::functions) fn is_stored(dir: &Path) -> bool {
    dir.join(META).is_file()
}

pub(in crate::functions) fn read_info(dir: &Path) -> AppResult<FileInfo> {
    Ok(serde_json::from_str(&std::fs::read_to_string(dir.join(META))?)?)
}

/// Les métadonnées lisibles des fichiers rangés sous `module_dir`.
pub(in crate::functions) fn infos(module_dir: &Path) -> Vec<FileInfo> {
    let Ok(entries) = std::fs::read_dir(module_dir) else { return Vec::new() };
    entries
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path().join(META)).ok())
        .filter_map(|text| serde_json::from_str::<FileInfo>(&text).ok())
        .collect()
}

pub(in crate::functions) fn make_folder(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

/// Le contenu puis les métadonnées, qui le rendent visible.
pub(in crate::functions) fn write(dir: &Path, info: &FileInfo, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::write(dir.join(&info.name), bytes)?;
    write_info(dir, info)
}

pub(in crate::functions) fn write_info(dir: &Path, info: &FileInfo) -> std::io::Result<()> {
    std::fs::write(dir.join(META), serde_json::to_vec_pretty(info).unwrap_or_default())
}

pub(in crate::functions) fn content(path: &Path) -> std::io::Result<Vec<u8>> {
    std::fs::read(path)
}

pub(in crate::functions) fn delete(dir: &Path) -> std::io::Result<()> {
    std::fs::remove_dir_all(dir)
}

/// Ce qu’est un chemin choisi ou déposé par l’utilisateur.
pub(in crate::functions) struct Source {
    pub is_dir: bool,
    pub is_file: bool,
    pub size: u64,
}

pub(in crate::functions) fn look_at(path: &Path) -> std::io::Result<Source> {
    std::fs::metadata(path).map(|metadata| Source { is_dir: metadata.is_dir(), is_file: metadata.is_file(), size: metadata.len() })
}

pub(in crate::functions) fn copy_out(file: &Path, target: &str) -> std::io::Result<()> {
    std::fs::copy(file, target).map(drop)
}

/// Ouvre le fichier avec le programme du système.
pub(in crate::functions) fn open_with_system(path: &Path) -> AppResult<()> {
    crate::platform::host_open::open_with_system(path, false)
}

/// Retire le dossier d’un fichier dont l’écriture a échoué.
pub(in crate::functions) fn discard_folder(dir: &Path) {
    crate::kernel::adapters::best_effort::remove_dir_all(dir);
}
