//! Dossier de travail d’une conversation d’agent, repris de OneApp (`open_with_text_editor`, `open_local_directory`) :
//! ouverture du dossier dans l’éditeur choisi dans les réglages ou dans l’explorateur du système.

use std::path::PathBuf;

use serde_json::Value;

use crate::agents::adapters::folder_files as files;
use crate::agents::adapters::workspace_open as open;
use crate::kernel::error::{arg, AppError, AppResult};
use crate::kernel::state::AppState;

pub async fn handle(_state: &AppState, command: &str, args: &Value) -> Option<AppResult<Value>> {
    let result = match command {
        "agentWorkspace.openEditor" => {
            let (command, path) = match (arg::<String>(args, "command"), arg::<String>(args, "path")) {
                (Ok(command), Ok(path)) => (command, path),
                (Err(error), _) | (_, Err(error)) => return Some(Err(error)),
            };
            blocking(move || {
                let directory = existing_directory(&path, "Le dossier à ouvrir dans l’éditeur")?;
                open::editor(&command, &directory).map_err(AppError::new)?.map(|()| Value::Null).map_err(|_| {
                    AppError::new("Impossible de lancer l’éditeur. Vérifiez la commande et son installation.")
                })
            })
            .await
        }
        "agentWorkspace.openExplorer" => {
            let path = match arg::<String>(args, "path") {
                Ok(path) => path,
                Err(error) => return Some(Err(error)),
            };
            blocking(move || {
                let directory = existing_directory(&path, "Le dossier à ouvrir")?;
                open::explorer(&directory)
                    .map(|()| Value::Null)
                    .map_err(|_| AppError::new("Impossible d’ouvrir le dossier dans l’explorateur."))
            })
            .await
        }
        _ => return None,
    };
    Some(result)
}

async fn blocking(work: impl FnOnce() -> AppResult<Value> + Send + 'static) -> AppResult<Value> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| AppError::new("L’opération sur le dossier de travail a été interrompue."))?
}

fn existing_directory(path: &str, subject: &str) -> AppResult<PathBuf> {
    let directory = PathBuf::from(path.trim());
    if path.trim().is_empty() || !files::is_folder(&directory) {
        return Err(AppError::new(format!("{subject} est introuvable : {path}")));
    }
    Ok(directory)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_dossier_absent_est_refuse() {
        assert!(existing_directory("/n/existe/pas", "Le dossier à ouvrir").is_err());
        assert!(existing_directory("  ", "Le dossier à ouvrir").is_err());
    }
}
