//! Les manifestes de l’espace sur le disque.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::Arc;

use serde::Serialize;

use crate::kernel::error::{AppError, AppResult};
use crate::space::ModuleManifest;

/// Manifestes déjà lus, relus dès que leur fichier change.
static MANIFESTS: crate::kernel::adapters::kept_json::Kept<ModuleManifest> = crate::kernel::adapters::kept_json::Kept::new();

/// Pourquoi un manifeste ne se lit pas : fichier absent, ou contenu refusé par `parse`.
pub(in crate::space) enum Unread {
    Missing,
    Broken(AppError),
}

impl From<io::Error> for Unread {
    fn from(_: io::Error) -> Self {
        Self::Missing
    }
}

pub(in crate::space) fn read_module(path: &Path, parse: impl FnOnce(&str) -> AppResult<ModuleManifest>) -> Result<Arc<ModuleManifest>, Unread> {
    MANIFESTS.read(path, |text| parse(text).map_err(Unread::Broken))
}

pub(in crate::space) fn forget_modules() {
    MANIFESTS.forget();
}

pub(in crate::space) fn is_file(path: &Path) -> bool {
    path.is_file()
}

pub(in crate::space) fn is_there(path: &Path) -> bool {
    path.exists()
}

pub(in crate::space) fn make_folders(root: &Path, names: &[&str]) -> io::Result<()> {
    names.iter().try_for_each(|name| fs::create_dir_all(root.join(name)))
}

pub(in crate::space) fn text(path: &Path) -> io::Result<String> {
    fs::read_to_string(path)
}

pub(in crate::space) fn write_text(path: &Path, text: &str) -> io::Result<()> {
    fs::write(path, text)
}

pub(in crate::space) fn write<T: Serialize>(path: &Path, value: &T) -> AppResult<()> {
    crate::platform::files::write_json(path, value)
}

pub(in crate::space) fn start_repository(root: &Path) -> AppResult<()> {
    crate::platform::git::init(root)
}
