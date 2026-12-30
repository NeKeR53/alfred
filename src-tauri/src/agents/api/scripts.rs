//! Le carnet d’un agent et ses scripts gardés : où ils sont dans l’espace, et ce qui manque pour en lancer un. Des
//! chemins et des lectures de l’espace, sans état : `automations` les lit sans passer par un port.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::{built_in_id, parse, ALFRED};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space::{valid_id, Space, LOCAL_DIR};

/// Dossier des fiches dans l’espace.
pub const DIR: &str = "agents";

pub fn agent_dir(space: &Space, id: &str) -> PathBuf {
    space.root.join(DIR).join(id)
}

pub fn notebook_dir(space: &Space, agent: &str) -> PathBuf {
    space.root.join(LOCAL_DIR).join(DIR).join(agent).join("carnet")
}

/// Fichier que le carnet accepte : une note en `.md`, ou un script gardé (`scripts/<nom>.ts`, AP-84).
fn is_note(relative: &str) -> bool {
    relative.ends_with(".md") || (relative.starts_with("scripts/") && relative.ends_with(".ts"))
}

/// Chemin d’un fichier du carnet : relatif, sans remontée (`is_note`).
pub fn note_path(dir: &Path, relative: &str) -> AppResult<PathBuf> {
    let relative = relative.trim().replace('\\', "/");
    let clean = !relative.is_empty()
        && relative.len() <= 200
        && is_note(&relative)
        && relative.split('/').all(|part| !part.is_empty() && part != "." && part != ".." && !part.contains(':'))
        && !relative.starts_with('/');
    if !clean {
        return Err(AppError::new("Chemin de note invalide : un fichier .md relatif au carnet (ex. clients.md), ou un script dans scripts/ (ex. scripts/derniers.ts)."));
    }
    Ok(dir.join(relative))
}

pub fn notes_of(dir: &Path) -> Vec<Value> {
    fn walk(root: &Path, dir: &Path, found: &mut Vec<Value>, depth: usize) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && depth < 4 {
                walk(root, &path, found, depth + 1);
            } else if found.len() < 500 {
                let relative = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                if !is_note(&relative) {
                    continue;
                }
                let size = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
                found.push(json!({ "path": relative, "bytes": size }));
            }
        }
    }
    let mut found = Vec::new();
    walk(dir, dir, &mut found, 0);
    found.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
    found
}

/// Forme gardée d’un script nommé par un agent : « scripts/<nom>.ts » est le sien ; le chemin que donnent ses consignes
/// (`…/.alfred/agents/<agent>/carnet/scripts/<nom>.ts`) marche aussi. Alfred, sans script de ce nom, prend celui du seul
/// agent qui l’a. Tout autre texte reste tel quel.
pub fn qualify(space: &Space, caller: &str, reference: &str) -> String {
    let text = reference.trim().replace('\\', "/");
    if !text.ends_with(".ts") {
        return reference.to_string();
    }
    let notebooks = format!("{LOCAL_DIR}/{DIR}/");
    if let Some((agent, path)) = text.rfind(&notebooks).and_then(|at| text[at + notebooks.len()..].split_once("/carnet/")) {
        return format!("{agent}/{path}");
    }
    let path = text.strip_prefix("./").unwrap_or(&text);
    if !path.starts_with("scripts/") {
        return text;
    }
    let has = |agent: &str| notebook_dir(space, agent).join(path).is_file();
    if caller == ALFRED && !has(ALFRED) {
        let owners: Vec<String> = notebooks_of(space).into_iter().filter(|agent| has(agent)).collect();
        if let [owner] = owners.as_slice() {
            return format!("{owner}/{path}");
        }
    }
    format!("{caller}/{path}")
}

/// Agents qui ont un carnet sur ce poste.
fn notebooks_of(space: &Space) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(space.root.join(LOCAL_DIR).join(DIR)) else { return Vec::new() };
    let mut found: Vec<String> = entries.flatten().filter_map(|entry| entry.file_name().into_string().ok()).filter(|id| valid_id(id)).collect();
    found.sort();
    found
}

/// Fichier du script ; l’erreur dit ce qui manque : l’agent, ou le script (retiré, renommé).
pub fn file(space: &Space, reference: &str) -> AppResult<PathBuf> {
    let (agent, path) = parse(reference).ok_or_else(|| AppError::new(format!("Script gardé « {reference} » : « <agent>/scripts/<nom>.ts » attendu.")))?;
    if !built_in_id(agent) && !agent_dir(space, agent).is_dir() {
        return Err(AppError::new(format!("L’agent « {agent} » n’existe plus : son script « {path} » ne tourne plus. Choisissez le script d’un autre agent.")));
    }
    let dir = notebook_dir(space, agent);
    let file = note_path(&dir, path)?;
    if file.is_file() {
        return Ok(file);
    }
    let known = script_names(&dir);
    let known = if known.is_empty() { "aucun".to_string() } else { known.join(", ") };
    Err(AppError::new(format!("Le script « {path} » est introuvable dans le carnet de l’agent « {agent} » : retiré, renommé ou jamais gardé. Scripts gardés : {known}.")))
}

/// Pourquoi le script ne peut pas tourner, ou `None`.
pub fn problem(space: &Space, reference: &str) -> Option<String> {
    file(space, reference).err().map(|error| error.message)
}

/// Scripts gardés d’un carnet, relatifs au carnet.
pub fn script_names(notebook: &Path) -> Vec<String> {
    notes_of(notebook)
        .iter()
        .filter_map(|note| note["path"].as_str())
        .filter(|path| path.starts_with("scripts/") && path.ends_with(".ts"))
        .map(str::to_string)
        .collect()
}
