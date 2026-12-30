//! Scripts gardés d’un agent (`scripts/<nom>.ts` de son carnet, AP-84) lancés par une automatisation (AP-97,
//! `docs/agents-et-pastille.md`).
//!
//! Une automatisation nomme un script gardé là où elle nommerait une fonction : « <agent>/scripts/<nom>.ts ». Le script
//! tourne en Code Mode avec la fiche de son agent (skills, capacités), sans conversation ni harnais, et avec les commandes
//! `alfred` de cet agent (AP-113). Le fichier est relu à chaque passage : la version actuelle tourne.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Value};

use crate::agent_roster::{agent_dir, built_in_id, note_path, notebook_dir, ALFRED, DIR};
use crate::app_db::AgentScope;
use crate::error::{AppError, AppResult};
use crate::space::types::{valid_id, Space, LOCAL_DIR};
use crate::state::AppState;

/// Sépare « <agent>/scripts/<nom>.ts » ; `None` : ce n’est pas un script gardé (« module/fonction »).
pub fn parse(reference: &str) -> Option<(&str, &str)> {
    reference.split_once('/').filter(|(agent, path)| valid_id(agent) && path.starts_with("scripts/") && path.ends_with(".ts"))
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
    let known = names(&dir);
    let known = if known.is_empty() { "aucun".to_string() } else { known.join(", ") };
    Err(AppError::new(format!("Le script « {path} » est introuvable dans le carnet de l’agent « {agent} » : retiré, renommé ou jamais gardé. Scripts gardés : {known}.")))
}

/// Pourquoi le script ne peut pas tourner, ou `None`.
pub fn problem(space: &Space, reference: &str) -> Option<String> {
    file(space, reference).err().map(|error| error.message)
}

/// Scripts gardés d’un carnet, relatifs au carnet.
fn names(notebook: &Path) -> Vec<String> {
    crate::agent_roster::notes_of(notebook)
        .iter()
        .filter_map(|note| note["path"].as_str())
        .filter(|path| path.starts_with("scripts/") && path.ends_with(".ts"))
        .map(str::to_string)
        .collect()
}

/// Les scripts gardés que propose la page Automatisations, avec les fonctions : un groupe par agent.
pub fn catalog(state: &AppState, space: &Space) -> Vec<Value> {
    let agents = crate::agent_roster::all(state).unwrap_or_default();
    let mut found = Vec::new();
    for agent in agents.iter().filter(|agent| agent.error.is_none()) {
        let id = &agent.definition.id;
        let dir = notebook_dir(space, id);
        for path in names(&dir) {
            let text = std::fs::read_to_string(dir.join(&path)).unwrap_or_default();
            let about = text.lines().next().and_then(|line| line.trim().strip_prefix("//")).map(str::trim).unwrap_or_default();
            found.push(json!({
                "reference": format!("{id}/{path}"),
                "module": format!("agent:{id}"),
                "moduleName": agent.definition.name,
                "id": path,
                "description": about,
                "runtime": "ts",
                "instances": [],
            }));
        }
    }
    found
}

/// Début du nom sous lequel les commandes `alfred` d’un script d’automatisation travaillent (AP-113) : un par
/// automatisation et par agent, sans conversation à l’écran.
const THREAD: &str = "auto-script-";

/// `conversation` est-elle le nom d’un script d’automatisation ?
pub fn is_thread(conversation: &str) -> bool {
    conversation.starts_with(THREAD)
}

/// Le script d’un passage. Ce qu’il a délégué s’arrête avec lui, même coupé par « Arrêter » (AP-25).
struct Passage<'a> {
    state: &'a AppState,
    thread: String,
}

impl Drop for Passage<'_> {
    fn drop(&mut self) {
        crate::blocking::run(|| crate::agents::delegation::passage_ended(self.state, &self.thread));
    }
}

/// Lance le script pour un passage : sa sortie, et les modules dont une fonction ou un état a été lu, même après un échec.
pub async fn run(state: &Arc<AppState>, space: &Space, reference: &str, scope: AgentScope, input: Value) -> (AppResult<Value>, Vec<String>) {
    let read = crate::blocking::run(|| -> AppResult<(String, String)> {
        let path = file(space, reference)?;
        let agent = parse(reference).map(|(agent, _)| agent.to_string()).unwrap_or_default();
        crate::agent_roster::usable(state, &agent)?;
        let code = std::fs::read_to_string(&path).map_err(|error| AppError::new(format!("Lecture de {} impossible : {error}", path.display())))?;
        Ok((agent, code))
    });
    let (agent, code) = match read {
        Ok(read) => read,
        Err(error) => return (Err(error), Vec::new()),
    };
    let automation = scope.module.split(':').nth(1).unwrap_or_default();
    let passage = Passage { state, thread: format!("{THREAD}{automation}-{agent}") };
    let (outcome, calls) = crate::code_mode::execute_for_agent(state, &agent, scope, &passage.thread, &code, input).await;
    // `alfred notify --failed` : le script déclare que le travail n’a pas pu se faire (AP-63).
    let declared = crate::pill::tell::take_failure(&passage.thread);
    let outcome = outcome.and_then(|output| declared.map_or(Ok(output), |cause| Err(AppError::new(cause))));
    let modules = calls
        .iter()
        .filter(|call| !call.starts_with("skill:") && !call.starts_with(crate::code_mode::ALFRED_CALL))
        .filter_map(|call| call.strip_prefix("état ").unwrap_or(call).split_once('/'))
        .map(|(module, _)| module.to_string())
        .collect();
    (outcome.map(parsed), modules)
}

/// Un script qui rend le texte JSON d’une commande (`stdout`) rend ce JSON, comme une fonction en Python ou en bash.
fn parsed(output: Value) -> Value {
    match output.as_str().map(serde_json::from_str::<Value>) {
        Some(Ok(value)) if value.is_object() || value.is_array() => value,
        _ => output,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_script_is_named_like_a_function() {
        assert_eq!(parse("outlook/scripts/releve.ts"), Some(("outlook", "scripts/releve.ts")));
        for other in ["ventes/releve", "scripts/releve.ts", "outlook/releve.ts", "Out Look/scripts/a.ts"] {
            assert_eq!(parse(other), None, "{other}");
        }
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        for text in [
            "scripts/a.ts",
            "./scripts/a.ts",
            r"scripts\a.ts",
            r"C:\Users\Alex D\espace\.alfred\agents\outlook\carnet\scripts\a.ts",
            "/tmp/espace/.alfred/agents/outlook/carnet/scripts/a.ts",
            ".alfred/agents/outlook/carnet/scripts/a.ts",
            "outlook/scripts/a.ts",
        ] {
            assert_eq!(qualify(&space, "outlook", text), "outlook/scripts/a.ts", "{text}");
        }
        assert_eq!(qualify(&space, "outlook", "ventes/releve"), "ventes/releve");
        // Alfred, sans script de ce nom, prend celui du seul agent qui l’a.
        let kept = notebook_dir(&space, "outlook").join("scripts");
        std::fs::create_dir_all(&kept).unwrap();
        std::fs::write(kept.join("a.ts"), "return 1;").unwrap();
        assert_eq!(qualify(&space, ALFRED, "scripts/a.ts"), "outlook/scripts/a.ts");
        assert_eq!(qualify(&space, "jira", "scripts/a.ts"), "jira/scripts/a.ts", "un autre agent nomme le sien");
    }

    #[test]
    fn a_path_never_leaves_the_notebook() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        for path in ["alfred/scripts/../../x.ts", "alfred/scripts//x.ts"] {
            assert!(problem(&space, path).unwrap().contains("invalide"), "{path}");
        }
    }
}
