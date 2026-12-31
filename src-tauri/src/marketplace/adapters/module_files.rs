//! Les dossiers de modules sur le disque : ceux de l’espace, ceux des clones et les copies préparées à côté.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::kernel::adapters::atomic;
use crate::kernel::error::AppResult;
use crate::kernel::space::{Space, MODULE_FILE, SPACE_FILE};
use crate::marketplace::api::SKIPPED;

pub(in crate::marketplace) const CHANGELOG: &str = "CHANGELOG.md";

/// Le dossier d’un module (ou d’un module à remplacer) est-il là ?
pub(in crate::marketplace) fn present(dir: &Path) -> bool {
    dir.exists()
}

pub(in crate::marketplace) fn has_manifest(dir: &Path) -> bool {
    dir.join(MODULE_FILE).is_file()
}

/// Le module a-t-il ce fichier ?
pub(in crate::marketplace) fn has_file(dir: &Path, relative: &str) -> bool {
    dir.join(relative).is_file()
}

pub(in crate::marketplace) fn is_script(path: &Path) -> bool {
    path.is_file()
}

/// Dossiers directs de `dir` qui contiennent un `module.json`.
pub(in crate::marketplace) fn with_manifest(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    entries
        .flatten()
        .filter(|entry| entry.path().join(MODULE_FILE).is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect()
}

pub(in crate::marketplace) fn manifest_text(dir: &Path) -> io::Result<String> {
    fs::read_to_string(dir.join(MODULE_FILE))
}

pub(in crate::marketplace) fn manifest_bytes(dir: &Path) -> io::Result<Vec<u8>> {
    fs::read(dir.join(MODULE_FILE))
}

pub(in crate::marketplace) fn write_manifest(dir: &Path, content: impl AsRef<[u8]>) -> io::Result<()> {
    fs::write(dir.join(MODULE_FILE), content)
}

/// Journal des versions du module ; `None` s’il n’en a pas.
pub(in crate::marketplace) fn changelog(dir: &Path) -> io::Result<Option<String>> {
    crate::kernel::adapters::best_effort::read_if_exists(&dir.join(CHANGELOG))
}

pub(in crate::marketplace) fn write_changelog(dir: &Path, text: &str) -> io::Result<()> {
    fs::write(dir.join(CHANGELOG), text)
}

/// Fichiers d’un dossier de module, triés ; les liens symboliques et `SKIPPED` sont ignorés, comme à la copie.
pub(in crate::marketplace) fn list(root: &Path) -> Vec<String> {
    fn walk(dir: &Path, prefix: &str, files: &mut Vec<String>) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else { continue };
            if SKIPPED.contains(&name.as_str()) {
                continue;
            }
            let relative = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => walk(&entry.path(), &relative, files),
                Ok(kind) if kind.is_file() => files.push(relative),
                _ => {}
            }
        }
    }
    let mut files = Vec::new();
    walk(root, "", &mut files);
    files.sort();
    files
}

/// Contenu d’un fichier du module ; `None` s’il est illisible.
pub(in crate::marketplace) fn content(dir: &Path, relative: &str) -> Option<Vec<u8>> {
    fs::read(dir.join(relative)).ok()
}

/// Copie un dossier de module. Les liens symboliques sont ignorés : un module partagé ne doit pas pouvoir
/// désigner, ni faire recopier, un fichier situé hors de son dossier.
pub(in crate::marketplace) fn copy(from: &Path, to: &Path) -> AppResult<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if SKIPPED.iter().any(|skipped| name == *skipped) {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy(&entry.path(), &to.join(&name))?;
        } else if kind.is_file() {
            fs::copy(entry.path(), to.join(&name))?;
        }
    }
    Ok(())
}

/// Déplace un dossier de module d’un seul geste : il réussit en entier, ou ne change rien.
pub(in crate::marketplace) fn rename(from: &Path, to: &Path) -> AppResult<()> {
    atomic::rename_dir(from, to)
}

pub(in crate::marketplace) fn remove(dir: &Path) -> AppResult<()> {
    atomic::remove_tree(dir)
}

/// Supprime un dossier devenu inutile ; un échec est seulement noté au journal.
pub(in crate::marketplace) fn discard(dir: &Path) {
    atomic::remove_tree_or_log(dir);
}

/// Dossier où préparer les copies et mettre de côté, hors git, sur le même volume que les modules.
pub(in crate::marketplace) fn staging_area(space: &Space) -> io::Result<PathBuf> {
    let tmp = space.local_dir().join("tmp");
    fs::create_dir_all(&tmp)?;
    Ok(tmp)
}

pub(in crate::marketplace) fn create_modules_dir(space: &Space) -> io::Result<()> {
    fs::create_dir_all(space.modules_dir())
}

/// Le fichier de l’espace (menu), tel qu’il est, pour pouvoir le remettre.
pub(in crate::marketplace) fn layout(space: &Space) -> Option<Vec<u8>> {
    fs::read(space.root.join(SPACE_FILE)).ok()
}

pub(in crate::marketplace) fn restore_layout(space: &Space, content: &[u8]) {
    crate::kernel::adapters::best_effort::write(&space.root.join(SPACE_FILE), content);
}

/// Retire les skills qu’une version d’avant embarquait dans un module publié.
pub(in crate::marketplace) fn drop_bundle(published: &Path) -> AppResult<()> {
    let old = published.join(crate::skills::api::BUNDLE_DIR);
    if old.exists() {
        fs::remove_dir_all(&old)?;
    }
    Ok(())
}
