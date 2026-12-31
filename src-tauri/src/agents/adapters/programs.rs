//! Les programmes du poste que lancent les harnais : les trouver, préparer leur commande, les arrêter tous.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use crate::kernel::error::AppResult;

/// Commande de ce programme, lancée dans `cwd`.
pub(in crate::agents) fn command(program: &Path, cwd: Option<&str>) -> Command {
    crate::platform::programs::command(program, cwd)
}

/// Programme `name` du poste, s’il y est.
pub(in crate::agents) fn resolve_program(name: &str) -> Option<PathBuf> {
    crate::platform::programs::resolve_program(name)
}

/// Chemin complet du programme `name` ; l’erreur dit qu’il manque.
pub(in crate::agents) fn located(name: &str) -> AppResult<PathBuf> {
    crate::platform::programs::resolve(name)
}

/// Vrai chemin, liens suivis.
pub(in crate::agents) fn real(path: &Path) -> PathBuf {
    crate::platform::programs::real(path)
}

/// Chemin de recherche des programmes du poste.
pub(crate) fn search_path() -> &'static str {
    crate::platform::programs::search_path()
}

/// Variables d’environnement d’Alfred, celles qu’un processus lancé peut recevoir.
pub(in crate::agents) fn environment() -> Vec<(String, String)> {
    std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        // Windows garde des variables cachées (`=C:`) qu’un processus ne reçoit pas par son environnement.
        .filter(|(name, _)| !name.is_empty() && !name.starts_with('='))
        .collect()
}

/// Dossier de l’exécutable d’Alfred, liens suivis.
#[cfg(windows)]
pub(in crate::agents) fn own_folder() -> Option<PathBuf> {
    std::env::current_exe().ok().and_then(|exe| exe.parent().map(real))
}

/// Ce que répond ce programme lancé avec ces arguments, sans entrée, sur un fil à part.
pub(in crate::agents) fn answer_of(program: PathBuf, arguments: &'static [&'static str]) -> tokio::task::JoinHandle<std::io::Result<Output>> {
    tokio::task::spawn_blocking(move || command(&program, None).args(arguments).stdin(Stdio::null()).output())
}

/// Ouvre cette adresse dans le navigateur.
pub(in crate::agents) fn open_in_browser(url: &str) -> Result<(), String> {
    crate::platform::host_open::url(url)
}

/// Lance ces arrêts en même temps et les attend.
pub(in crate::agents) fn all_at_once(stops: Vec<Box<dyn FnOnce() + Send>>) {
    crate::platform::process_tree::all_at_once(stops);
}
