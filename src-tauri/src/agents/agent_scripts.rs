//! Scripts gardés d’un agent (`scripts/<nom>.ts` de son carnet, AP-84) lancés par une automatisation (AP-97,
//! `docs/agents-et-pastille.md`).
//!
//! Une automatisation nomme un script gardé là où elle nommerait une fonction : « <agent>/scripts/<nom>.ts ». Le script
//! tourne en Code Mode avec la fiche de son agent (skills, capacités), sans conversation ni harnais, et avec les commandes
//! `alfred` de cet agent (AP-113). Le fichier est relu à chaque passage : la version actuelle tourne.

pub use crate::agents::api::parse;
use std::sync::Arc;

use serde_json::{json, Value};

pub use crate::agents::api::scripts::{file, qualify};
use crate::agents::api::scripts::script_names;
use crate::agents::agent_roster::notebook_dir;
#[cfg(test)]
use crate::agents::agent_roster::ALFRED;
use crate::kernel::app_db::AgentScope;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space::Space;
use crate::kernel::state::AppState;

/// Les scripts gardés que propose la page Automatisations, avec les fonctions : un groupe par agent.
pub fn catalog(state: &AppState, space: &Space) -> Vec<Value> {
    let agents = crate::agents::agent_roster::all(state).unwrap_or_default();
    let mut found = Vec::new();
    for agent in agents.iter().filter(|agent| agent.error.is_none()) {
        let id = &agent.definition.id;
        let dir = notebook_dir(space, id);
        for path in script_names(&dir) {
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
        crate::kernel::blocking::run(|| crate::agents::delegation::passage_ended(self.state, &self.thread));
    }
}

/// Lance le script pour un passage : sa sortie, et les modules dont une fonction ou un état a été lu, même après un échec.
pub async fn run(state: &Arc<AppState>, space: &Space, reference: &str, scope: AgentScope, input: Value) -> (AppResult<Value>, Vec<String>) {
    let read = crate::kernel::blocking::run(|| -> AppResult<(String, String)> {
        let path = file(space, reference)?;
        let agent = parse(reference).map(|(agent, _)| agent.to_string()).unwrap_or_default();
        crate::agents::agent_roster::usable(state, &agent)?;
        let code = std::fs::read_to_string(&path).map_err(|error| AppError::new(format!("Lecture de {} impossible : {error}", path.display())))?;
        Ok((agent, code))
    });
    let (agent, code) = match read {
        Ok(read) => read,
        Err(error) => return (Err(error), Vec::new()),
    };
    let automation = scope.module.split(':').nth(1).unwrap_or_default();
    let passage = Passage { state, thread: format!("{THREAD}{automation}-{agent}") };
    let (outcome, calls) = state.port::<dyn crate::skills::api::CodeMode>().execute_for_agent(state, &agent, scope, &passage.thread, &code, input).await;
    // `alfred notify --failed` : le script déclare que le travail n’a pas pu se faire (AP-63).
    let declared = state.port::<dyn crate::kernel::contracts::user::Activity>().take_failure(&passage.thread);
    let outcome = outcome.and_then(|output| declared.map_or(Ok(output), |cause| Err(AppError::new(cause))));
    let modules = calls
        .iter()
        .filter(|call| !call.starts_with("skill:") && !call.starts_with(crate::skills::api::ALFRED_CALL))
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
            assert!(crate::agents::api::scripts::problem(&space, path).unwrap().contains("invalide"), "{path}");
        }
    }
}
