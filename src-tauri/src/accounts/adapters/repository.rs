//! Git dans les dépôts des dossiers accordés. Les arguments, l’environnement et les vérifications à faire viennent du
//! métier (`folder_git.rs`).

use std::path::Path;

use crate::kernel::error::AppResult;

// La forme d’un commit, et la lecture de ce que git rend : rien n’est exécuté ici.
pub(in crate::accounts) use crate::platform::git::{parse_log, Commit, LOG_FORMAT};
pub(in crate::accounts) use crate::platform::git_network::{dubious_repository, explain_remote, redact, stderr_of};

/// Échoue si la configuration du dépôt lancerait un autre programme, hors des clés `allowed`.
pub(in crate::accounts) fn ensure_safe_config(dir: &Path, allowed: &[&str]) -> AppResult<()> {
    crate::platform::git::ensure_safe_config_allowing(dir, allowed)
}

/// git local, sans vérification de la configuration ; la sortie standard en octets.
pub(in crate::accounts) fn run(dir: &Path, args: &[&str], env: &[(&str, String)]) -> AppResult<Vec<u8>> {
    crate::platform::git::run_unchecked(dir, args, env)
}

/// git local, configuration vérifiée ; la sortie en texte.
pub(in crate::accounts) fn run_checked(dir: &Path, args: &[&str]) -> AppResult<String> {
    crate::platform::git::run(dir, args)
}

/// git sur le réseau : identifiants du poste, proxy et certificats du système.
pub(in crate::accounts) fn over_network(dir: &Path, args: &[&str], env: &[(&str, String)]) -> AppResult<String> {
    crate::platform::git_network::remote_git_with(dir, args, env)
}

/// Les arguments qui signent un commit du nom de l’utilisateur.
pub(in crate::accounts) fn user_identity(dir: &Path) -> Vec<&'static str> {
    crate::platform::git::user_identity_args(dir)
}
