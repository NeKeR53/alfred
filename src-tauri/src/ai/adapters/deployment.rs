//! Ce que le déploiement pose autour d’Alfred : les variables au lancement, celles lues au build, les fichiers.

use std::path::{Path, PathBuf};

/// Une variable au lancement, rognée ; vide vaut absente.
pub(in crate::ai) fn launch_variable(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|value| value.trim().to_string()).filter(|value| !value.is_empty())
}

/// Les variables lues au build (`build.rs` les déclare ; absentes du dépôt).
pub(in crate::ai) fn built_variable(name: &str) -> Option<String> {
    let value = match name {
        "ALFRED_AI_SERVICE_URL" => option_env!("ALFRED_AI_SERVICE_URL"),
        "ALFRED_AI_SERVICE_KEY" => option_env!("ALFRED_AI_SERVICE_KEY"),
        "ALFRED_AI_SERVICE_MODELS" => option_env!("ALFRED_AI_SERVICE_MODELS"),
        "ALFRED_AI_SERVICE_NAME" => option_env!("ALFRED_AI_SERVICE_NAME"),
        "ALFRED_AI_SERVICE_AUTH" => option_env!("ALFRED_AI_SERVICE_AUTH"),
        "ALFRED_AI_SERVICE_VOICE" => option_env!("ALFRED_AI_SERVICE_VOICE"),
        _ => None,
    };
    value.map(str::trim).filter(|value| !value.is_empty()).map(str::to_string)
}

/// Les endroits où un fichier de déploiement `name` peut être, dans l’ordre : le chemin imposé, le dossier de
/// données, à côté de l’exécutable, puis `Resources` de l’app sur Mac.
pub(in crate::ai) fn deployment_files(imposed: Option<String>, data_dir: &Path, name: &str) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = imposed.map(PathBuf::from).into_iter().collect();
    files.push(data_dir.join(name));
    if let Some(dir) = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)) {
        files.push(dir.join(name));
        files.push(dir.join("../Resources").join(name));
    }
    files
}

/// Le texte d’un fichier de déploiement, s’il est là.
pub(in crate::ai) fn deployment_text(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}
