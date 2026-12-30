//! Dossier de travail d’une conversation d’agent, repris de OneApp (`open_with_text_editor`, `open_local_directory`) :
//! ouverture du dossier dans l’éditeur choisi dans les réglages ou dans l’explorateur du système.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::error::{arg, AppError, AppResult};
use crate::state::AppState;

/// Emplacement du dossier dans la commande de l’éditeur.
pub const TEXT_EDITOR_DIRECTORY_PLACEHOLDER: &str = "{{directory}}";

pub async fn handle(_state: &AppState, command: &str, args: &Value) -> Option<AppResult<Value>> {
    let result = match command {
        "agentWorkspace.openEditor" => {
            let (command, path) = match (arg::<String>(args, "command"), arg::<String>(args, "path")) {
                (Ok(command), Ok(path)) => (command, path),
                (Err(error), _) | (_, Err(error)) => return Some(Err(error)),
            };
            blocking(move || {
                let directory = existing_directory(&path, "Le dossier à ouvrir dans l’éditeur")?;
                let mut editor = text_editor_command(&command, &directory).map_err(AppError::new)?;
                editor.current_dir(&directory);
                editor.spawn().map(|_| Value::Null).map_err(|_| {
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
                tauri_plugin_opener::open_path(&directory, None::<&str>)
                    .map(|_| Value::Null)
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
    if path.trim().is_empty() || !directory.is_dir() {
        return Err(AppError::new(format!("{subject} est introuvable : {path}")));
    }
    Ok(directory)
}

/// Découpe la commande de l’éditeur en arguments ; les guillemets regroupent un chemin qui contient des espaces.
fn split_text_editor_command(template: &str) -> Result<Vec<String>, String> {
    let mut arguments = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut token_started = false;
    for character in template.chars() {
        match character {
            '"' => {
                quoted = !quoted;
                token_started = true;
            }
            character if character.is_whitespace() && !quoted => {
                if token_started {
                    arguments.push(std::mem::take(&mut current));
                    token_started = false;
                }
            }
            character => {
                current.push(character);
                token_started = true;
            }
        }
    }
    if quoted {
        return Err("La commande de l’éditeur contient des guillemets non fermés.".into());
    }
    if token_started {
        arguments.push(current);
    }
    if arguments.is_empty() {
        return Err("Saisissez la commande de lancement de l’éditeur.".into());
    }
    Ok(arguments)
}

#[cfg(windows)]
fn find_windows_editor_program(program: &str, search_paths: &[PathBuf], install_roots: &[PathBuf]) -> Option<PathBuf> {
    let requested = PathBuf::from(program);
    let file_names = if requested.extension().is_some() {
        vec![requested.clone()]
    } else {
        ["exe", "com", "cmd", "bat"].into_iter().map(|extension| requested.with_extension(extension)).collect()
    };
    if requested.is_absolute() || requested.parent().is_some_and(|parent| !parent.as_os_str().is_empty()) {
        return file_names.into_iter().find(|candidate| candidate.is_file());
    }
    for directory in search_paths {
        if let Some(candidate) =
            file_names.iter().map(|file_name| directory.join(file_name)).find(|candidate| candidate.is_file())
        {
            return Some(candidate);
        }
    }
    let fallback_paths: &[&str] = if program.eq_ignore_ascii_case("code")
        || program.eq_ignore_ascii_case("code.exe")
        || program.eq_ignore_ascii_case("code.cmd")
    {
        &["Microsoft VS Code/Code.exe", "Programs/Microsoft VS Code/Code.exe"]
    } else if program.eq_ignore_ascii_case("codium")
        || program.eq_ignore_ascii_case("codium.exe")
        || program.eq_ignore_ascii_case("codium.cmd")
    {
        &["VSCodium/VSCodium.exe", "Programs/VSCodium/VSCodium.exe", "apps/vscodium/current/VSCodium.exe"]
    } else {
        &[]
    };
    install_roots.iter().find_map(|root| {
        fallback_paths.iter().find_map(|relative_path| {
            let candidate = root.join(relative_path);
            candidate.is_file().then_some(candidate)
        })
    })
}

#[cfg(windows)]
fn windows_editor_program(program: &str) -> Option<PathBuf> {
    use std::env;
    let search_paths = env::var_os("PATH").map(|paths| env::split_paths(&paths).collect::<Vec<_>>()).unwrap_or_default();
    let mut install_roots = ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)", "SCOOP"]
        .into_iter()
        .filter_map(env::var_os)
        .map(PathBuf::from)
        .collect::<Vec<_>>();
    if let Some(user_profile) = env::var_os("USERPROFILE") {
        install_roots.push(PathBuf::from(user_profile).join("scoop"));
    }
    find_windows_editor_program(program, &search_paths, &install_roots)
}

/// Commande de l’éditeur, le dossier substitué à `{{directory}}` dans chaque argument.
pub(crate) fn text_editor_command(template: &str, directory: &Path) -> Result<Command, String> {
    if !template.contains(TEXT_EDITOR_DIRECTORY_PLACEHOLDER) {
        return Err(format!("Ajoutez {TEXT_EDITOR_DIRECTORY_PLACEHOLDER} pour transmettre le dossier à l’éditeur."));
    }
    let directory = directory.to_string_lossy();
    let arguments = split_text_editor_command(template)?
        .into_iter()
        .map(|argument| argument.replace(TEXT_EDITOR_DIRECTORY_PLACEHOLDER, &directory))
        .collect::<Vec<_>>();
    let (program, arguments) =
        arguments.split_first().ok_or_else(|| "Saisissez la commande de lancement de l’éditeur.".to_string())?;
    #[cfg(windows)]
    let mut command = Command::new(windows_editor_program(program).ok_or_else(|| {
        format!(
            "La commande « {program} » est introuvable. Vérifiez son installation ou indiquez le chemin complet de l’éditeur."
        )
    })?);
    #[cfg(not(windows))]
    let mut command = Command::new(program);
    command.args(arguments);
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_commande_de_l_editeur_recoit_le_dossier() {
        assert_eq!(
            split_text_editor_command(r#"code --reuse-window "{{directory}}""#).unwrap(),
            ["code", "--reuse-window", "{{directory}}"]
        );
        assert!(split_text_editor_command(r#"code "{{directory}}"#).unwrap_err().contains("guillemets"));
        assert!(text_editor_command("code", Path::new("/tmp")).unwrap_err().contains("{{directory}}"));
        #[cfg(not(windows))]
        {
            let command = text_editor_command(r#"code -n "{{directory}}""#, Path::new("/tmp/mon dossier")).unwrap();
            let args: Vec<_> = command.get_args().map(|arg| arg.to_string_lossy().to_string()).collect();
            assert_eq!(command.get_program(), "code");
            assert_eq!(args, ["-n", "/tmp/mon dossier"]);
        }
    }

    #[test]
    fn un_dossier_absent_est_refuse() {
        assert!(existing_directory("/n/existe/pas", "Le dossier à ouvrir").is_err());
        assert!(existing_directory("  ", "Le dossier à ouvrir").is_err());
    }
}
