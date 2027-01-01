//! Les fichiers d’un carnet d’agent : notes et scripts gardés (`scripts/<nom>.ts`, AP-84), et le nom sous lequel une
//! automatisation les fait travailler.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::agents::adapters::agent_notebook_files as files;
use crate::agents::api::scripts::{agent_dir, notebook_dir, DIR};
use crate::agents::api::{built_in_id, parse, ALFRED};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space::{valid_id, Space, LOCAL_DIR};

/// Fichier que le carnet accepte : une note en `.md`, ou un script gardé (`scripts/<nom>.ts`, AP-84).
pub(super) fn is_note(relative: &str) -> bool {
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
    let mut found: Vec<Value> = files::files_below(dir, 4, 500, is_note).into_iter().map(|(path, size)| json!({ "path": path, "bytes": size })).collect();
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
    let has = |agent: &str| files::is_file(&notebook_dir(space, agent).join(path));
    if caller == ALFRED && !has(ALFRED) {
        let owners: Vec<String> = notebooks_of(space).into_iter().filter(|agent| has(agent)).collect();
        if let [owner] = owners.as_slice() {
            return format!("{owner}/{path}");
        }
    }
    format!("{caller}/{path}")
}

/// Agents qui ont un carnet sur ce poste.
pub(super) fn notebooks_of(space: &Space) -> Vec<String> {
    let mut found: Vec<String> = files::names_in(&space.root.join(LOCAL_DIR).join(DIR)).into_iter().filter(|id| valid_id(id)).collect();
    found.sort();
    found
}

/// Fichier du script ; l’erreur dit ce qui manque : l’agent, ou le script (retiré, renommé).
pub fn file(space: &Space, reference: &str) -> AppResult<PathBuf> {
    let (agent, path) = parse(reference).ok_or_else(|| AppError::new(format!("Script gardé « {reference} » : « <agent>/scripts/<nom>.ts » attendu.")))?;
    if !built_in_id(agent) && !files::is_folder(&agent_dir(space, agent)) {
        return Err(AppError::new(format!("L’agent « {agent} » n’existe plus : son script « {path} » ne tourne plus. Choisissez le script d’un autre agent.")));
    }
    let dir = notebook_dir(space, agent);
    let file = note_path(&dir, path)?;
    if files::is_file(&file) {
        return Ok(file);
    }
    let known = script_names(&dir);
    let known = if known.is_empty() { "aucun".to_string() } else { known.join(", ") };
    Err(AppError::new(format!("Le script « {path} » est introuvable dans le carnet de l’agent « {agent} » : retiré, renommé ou jamais gardé. Scripts gardés : {known}.")))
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

/// Début du nom sous lequel les commandes `alfred` d’un script d’automatisation travaillent (AP-113) : un par
/// automatisation et par agent, sans conversation à l’écran.
pub(super) const THREAD: &str = "auto-script-";

/// `conversation` est-elle le nom d’un script d’automatisation ?
pub fn is_thread(conversation: &str) -> bool {
    conversation.starts_with(THREAD)
}
