//! L’environnement Python d’un module sur le disque : interpréteur, paquets installés, marqueur.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::Value;

use crate::kernel::error::AppResult;

/// Le marqueur d’un environnement, s’il se lit.
pub(in crate::functions) fn marker(file: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()
}

pub(in crate::functions) fn write_marker(file: &Path, text: &str) -> AppResult<()> {
    std::fs::write(file, text)?;
    Ok(())
}

/// Le dossier des environnements, créé au besoin.
pub(in crate::functions) fn make_root(root: &Path) -> AppResult<()> {
    std::fs::create_dir_all(root)?;
    Ok(())
}

/// Retire l’environnement, s’il existe.
pub(in crate::functions) fn remove(env: &Path) -> AppResult<()> {
    if env.exists() {
        std::fs::remove_dir_all(env)?;
    }
    Ok(())
}

/// Ce que `python --version` écrit ; `None` : l’interpréteur ne part pas.
pub(in crate::functions) fn version_output(python: &Path) -> Option<String> {
    let output = std::process::Command::new(python).arg("--version").output().ok()?;
    Some(format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr)))
}

/// Dossier des paquets de l’environnement : `lib/python3.x/site-packages`, ou `Lib/site-packages` sous Windows.
pub(in crate::functions) fn site_packages(env: &Path) -> Option<PathBuf> {
    let direct = env.join("Lib").join("site-packages");
    if cfg!(windows) {
        return direct.is_dir().then_some(direct);
    }
    std::fs::read_dir(env.join("lib"))
        .ok()?
        .flatten()
        .map(|entry| entry.path().join("site-packages"))
        .find(|candidate| candidate.is_dir())
}

/// Paquets installés, par le nom de leur dossier `*.dist-info`, triés.
pub(in crate::functions) fn distributions(site: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(site)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.ends_with(".dist-info"))
        .collect();
    names.sort();
    names
}

/// L’inventaire d’un paquet (`RECORD`).
pub(in crate::functions) fn record(site: &Path, distribution: &str) -> Option<String> {
    std::fs::read_to_string(site.join(distribution).join("RECORD")).ok()
}

/// La taille d’un fichier ; `None` : il manque.
pub(in crate::functions) fn size(file: &Path) -> Option<u64> {
    std::fs::metadata(file).ok().map(|found| found.len())
}

/// Date du fichier le plus récent d’extension `extension` sous `dir`, hors des dossiers `skipped`, en parcourant au
/// plus `limit` entrées.
pub(in crate::functions) fn newest(dir: &Path, extension: &str, skipped: &[&str], limit: usize) -> Option<SystemTime> {
    let mut newest: Option<SystemTime> = None;
    let mut stack = vec![dir.to_path_buf()];
    let mut seen = 0;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            seen += 1;
            if seen > limit {
                return newest;
            }
            let path = entry.path();
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                let name = entry.file_name();
                if !skipped.iter().any(|skipped| name == *skipped) {
                    stack.push(path);
                }
            } else if path.extension().is_some_and(|found| found == extension) {
                if let Ok(modified) = entry.metadata().and_then(|metadata| metadata.modified()) {
                    newest = Some(newest.map_or(modified, |newest| newest.max(modified)));
                }
            }
        }
    }
    newest
}

/// Le journal d’installation ; un échec d’écriture ne change rien à l’installation.
pub(in crate::functions) fn write_log(file: &Path, log: &str) {
    crate::kernel::adapters::best_effort::write(file, log);
}

pub(in crate::functions) fn forget_marker(file: &Path) {
    crate::kernel::adapters::best_effort::remove_file(file);
}
