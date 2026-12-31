//! Thèmes de l’utilisateur : un fichier JSON par thème (format `socle-theme/1` de socle-ui), dans le dossier
//! `themes` des données d’Alfred. Un fichier se copie, se partage et se relit tel quel. Rust ne lit pas les couleurs :
//! l’interface valide chaque thème par `parseTheme` de socle-ui, à la lecture comme à l’import. Le choix du thème, de
//! la langue et de la taille du texte sont des préférences ordinaires (`settings.set`, clés `appearance.*`).

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::kernel::error::{arg, AppError, AppResult};
use crate::kernel::state::AppState;

/// Au-delà, ce n’est pas un thème : un thème complet tient en quelques kilo-octets.
const MAX_THEME_BYTES: u64 = 256 * 1024;
/// Au-delà, le dossier n’est plus une liste de thèmes qu’on choisit dans un menu.
const MAX_THEMES: usize = 200;

pub async fn handle(state: &AppState, command: &str, args: &Value) -> Option<AppResult<Value>> {
    let result = match command {
        "themes.list" => list(&folder(state)),
        "themes.save" => (|| {
            let name: String = arg(args, "name")?;
            let content: String = arg(args, "content")?;
            save(&folder(state), &name, &content)
        })(),
        "themes.delete" => (|| {
            let name: String = arg(args, "name")?;
            delete(&folder(state), &name)
        })(),
        "themes.read" => (|| {
            let path: String = arg(args, "path")?;
            read_bounded(Path::new(&path)).map(Value::String)
        })(),
        "themes.export" => (|| {
            let destination: String = arg(args, "destination")?;
            let content: String = arg(args, "content")?;
            crate::kernel::adapters::atomic::write_atomic(Path::new(&destination), &content)?;
            Ok(Value::Null)
        })(),
        _ => return None,
    };
    Some(result)
}

/// Délai d’une demande de thème à l’interface : lire, vérifier ou enregistrer un thème prend un instant.
const AGENT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

/// Commande `theme` de l’agent (`list`, `read`, `check`, `save`, `use`). Seule l’interface sait lire un thème et en
/// vérifier les contrastes (socle-ui) : le cœur lui pose la question (`agent:theme`, `src/shell/agentThemes.ts`), et
/// elle applique un thème activé à l’écran.
pub(crate) async fn agent_tool(state: &AppState, args: &Value) -> AppResult<Value> {
    let action: String = arg(args, "action")?;
    if !["list", "read", "check", "save", "use"].contains(&action.as_str()) {
        return Err(AppError::new(format!("Action de thème inconnue : « {action} » (list, read, check, save ou use).")));
    }
    let mut payload = json!({ "action": action });
    for key in ["name", "theme", "replace", "use", "textScale", "accent"] {
        if let Some(value) = args.get(key).filter(|value| !value.is_null()) {
            payload[key] = value.clone();
        }
    }
    // Un thème donné en texte JSON (`--theme '{…}'`) est lu ici : l’interface reçoit toujours un objet.
    if let Some(text) = payload.get("theme").and_then(Value::as_str) {
        payload["theme"] = serde_json::from_str(text)
            .map_err(|error| AppError::new(format!("theme : JSON illisible ({error}).")))?;
    }
    state.ask_ui("agent:theme", payload, AGENT_TIMEOUT).await
}

fn folder(state: &AppState) -> PathBuf {
    state.data_dir.join("themes")
}

/// Nom de fichier d’un thème : son `name` (minuscules, chiffres, tirets), comme `ThemeEditor` le tire du libellé.
fn checked_name(name: &str) -> AppResult<&str> {
    let valid = !name.is_empty()
        && name.len() <= 64
        && name.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && !name.starts_with('-');
    if valid {
        Ok(name)
    } else {
        Err(AppError::new(format!(
            "Nom de thème invalide : « {name} ». Il faut des minuscules, des chiffres et des tirets, 64 caractères au plus."
        )))
    }
}

/// Thèmes du dossier, triés par nom de fichier. Un fichier illisible est rendu avec son erreur, jamais tu.
fn list(folder: &Path) -> AppResult<Value> {
    let mut themes = Vec::new();
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(json!({ "folder": folder.to_string_lossy(), "themes": themes }));
        }
        Err(error) => return Err(error.into()),
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("json"))
        .collect();
    paths.sort();
    for path in paths.into_iter().take(MAX_THEMES) {
        let file = path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
        match read_bounded(&path).and_then(|text| serde_json::from_str::<Value>(&text).map_err(AppError::from)) {
            Ok(content) => themes.push(json!({ "file": file, "content": content })),
            Err(error) => themes.push(json!({ "file": file, "content": Value::Null, "error": error.message })),
        }
    }
    Ok(json!({ "folder": folder.to_string_lossy(), "themes": themes }))
}

fn save(folder: &Path, name: &str, content: &str) -> AppResult<Value> {
    let name = checked_name(name)?;
    serde_json::from_str::<Value>(content)?;
    if content.len() as u64 > MAX_THEME_BYTES {
        return Err(AppError::new("Ce thème est trop gros pour être enregistré (256 Ko au plus)."));
    }
    let path = folder.join(format!("{name}.json"));
    crate::kernel::adapters::atomic::write_atomic(&path, content)?;
    Ok(json!({ "file": format!("{name}.json"), "path": path.to_string_lossy() }))
}

fn delete(folder: &Path, name: &str) -> AppResult<Value> {
    let name = checked_name(name)?;
    match fs::remove_file(folder.join(format!("{name}.json"))) {
        Ok(()) => Ok(Value::Null),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Value::Null),
        Err(error) => Err(error.into()),
    }
}

/// Texte d’un fichier de thème choisi par l’utilisateur (import), refusé au-delà de 256 Ko.
fn read_bounded(path: &Path) -> AppResult<String> {
    let metadata =
        fs::metadata(path).map_err(|_| AppError::new(format!("Fichier introuvable : {}", path.display())))?;
    if metadata.is_dir() {
        return Err(AppError::new("Ce chemin est un dossier."));
    }
    if metadata.len() > MAX_THEME_BYTES {
        return Err(AppError::new("Ce fichier est trop gros pour être un thème (256 Ko au plus)."));
    }
    fs::read_to_string(path).map_err(|error| AppError::new(format!("Fichier illisible : {error}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_theme_is_listed_then_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("themes");
        let empty = list(&folder).unwrap();
        assert_eq!(empty["themes"].as_array().unwrap().len(), 0);

        save(&folder, "mon-theme", r#"{"format":"socle-theme/1","name":"mon-theme"}"#).unwrap();
        fs::write(folder.join("casse.json"), "{pas du json").unwrap();
        let listed = list(&folder).unwrap();
        let themes = listed["themes"].as_array().unwrap();
        assert_eq!(themes.len(), 2);
        assert_eq!(themes[0]["file"], "casse.json");
        assert!(themes[0]["error"].as_str().unwrap().contains("JSON"));
        assert_eq!(themes[1]["content"]["name"], "mon-theme");

        delete(&folder, "mon-theme").unwrap();
        delete(&folder, "mon-theme").unwrap();
        assert_eq!(list(&folder).unwrap()["themes"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn a_name_cannot_leave_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["../x", "a/b", "", "Majuscule", "-x", "x.json"] {
            assert!(save(dir.path(), name, "{}").is_err(), "{name}");
        }
        assert!(save(dir.path(), "ok", "pas du json").is_err());
    }
}
