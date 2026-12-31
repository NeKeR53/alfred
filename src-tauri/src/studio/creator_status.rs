//! Tableau de bord du créateur : ce qui reste à faire pour chaque module développé dans l’espace.
//!
//! `modules.overview` dit déjà, sans git, où chaque module est publié et s’il a changé depuis. Ce module ajoute ce qui
//! coûte une lecture de git, en une seule commande pour tous les modules :
//! - les fichiers changés depuis chaque publication (contre le clone local du marketplace, sans réseau) ;
//! - les fichiers de son dossier pas encore enregistrés dans l’espace, et les commits de l’espace qui le touchent et
//!   ne sont pas encore poussés vers son dépôt distant (le dépôt de l’équipe).
//!
//! `modules.check` lance `check` sur un module, comme l’agent le fait (pages, fonctions, tests de lecture).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use serde_json::{json, Value};

use crate::kernel::error::{arg, AppResult};
use crate::platform::git;
use crate::kernel::space::Space;
use crate::kernel::state::AppState;

/// Conversation au nom de laquelle le tableau de bord lance `check` : sans périmètre, comme l’utilisateur.
const CHECKER: &str = "tableau-createur";

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    match command {
        "modules.creatorStatus" => Some(status(state)),
        "modules.check" => Some(check(state, args).await),
        _ => None,
    }
}

/// `{ modules: [{ module, publications, git }], git: { repository, upstream, error } }` : un élément par module
/// développé ici (ni installé tel quel d’un marketplace, ni lecture seule).
pub fn status(state: &AppState) -> AppResult<Value> {
    let Some(space) = state.try_space() else { return Ok(json!({ "modules": [], "git": Value::Null })) };
    let modules: Vec<(String, crate::space::api::ModuleManifest)> = space
        .module_ids()
        .into_iter()
        .filter_map(|id| space.module(&id).ok().map(|manifest| (id, manifest)))
        .filter(|(_, manifest)| !manifest.read_only())
        .collect();
    let repository = space_git(&space);
    let shared = state.port::<dyn crate::marketplace::api::SharedModules>();
    let rows: Vec<Value> = modules
        .iter()
        .map(|(id, manifest)| {
            let publications: Vec<Value> = manifest
                .published
                .iter()
                .map(|publication| {
                    let files = shared.changed_files_since(
                        state,
                        &space,
                        id,
                        &publication.marketplace,
                        &publication.commit,
                    );
                    json!({
                        "source": publication.marketplace,
                        "version": publication.version,
                        "changedFiles": files,
                    })
                })
                .collect();
            let git = match &repository {
                Ok(repo) => json!({
                    "uncommitted": repo.uncommitted.get(id).map_or(0, BTreeSet::len),
                    "unpushed": repo.upstream.as_ref().map(|_| repo.unpushed.get(id).map_or(0, BTreeSet::len)),
                }),
                Err(_) => Value::Null,
            };
            json!({ "module": id, "publications": publications, "git": git })
        })
        .collect();
    let git = match repository {
        Ok(repo) => json!({ "repository": true, "upstream": repo.upstream, "error": Value::Null }),
        Err(error) => json!({ "repository": false, "upstream": Value::Null, "error": error }),
    };
    Ok(json!({ "modules": rows, "git": git }))
}

/// État git de l’espace, rangé par module : fichiers non enregistrés et commits non poussés.
struct SpaceGit {
    upstream: Option<String>,
    uncommitted: BTreeMap<String, BTreeSet<String>>,
    unpushed: BTreeMap<String, BTreeSet<String>>,
}

/// Module d’un chemin relatif à la racine de l’espace (`modules/<id>/…`).
fn module_of(path: &str, prefix: &str) -> Option<String> {
    let rest = path.trim_start_matches('"').strip_prefix(prefix)?;
    let id = rest.split('/').next()?;
    (!id.is_empty()).then(|| id.to_string())
}

/// Trois appels à git pour tout l’espace, jamais un par module. `Err` : l’espace n’est pas un dépôt lisible.
fn space_git(space: &Space) -> Result<SpaceGit, String> {
    let root = &space.root;
    let prefix = modules_prefix(space);
    let status = git::run(root, &["status", "--porcelain=v1", "--untracked-files=all", "--", &prefix])
        .map_err(|error| error.message)?;
    let mut uncommitted: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for line in status.lines() {
        // « XY chemin » ; un renommage écrit « ancien -> nouveau » : le nouveau compte.
        let path = line.get(3..).unwrap_or_default();
        let path = path.rsplit(" -> ").next().unwrap_or(path);
        if let Some(id) = module_of(path, &prefix) {
            uncommitted.entry(id).or_default().insert(path.to_string());
        }
    }
    let upstream = git::run(root, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"])
        .ok()
        .filter(|name| !name.is_empty());
    let mut unpushed: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    if upstream.is_some() {
        let log = git::run(root, &["log", "--format=%x1e%H", "--name-only", "@{upstream}..HEAD", "--", &prefix])
            .map_err(|error| error.message)?;
        for commit in log.split('\u{1e}').filter(|chunk| !chunk.trim().is_empty()) {
            let mut lines = commit.lines();
            let Some(hash) = lines.next().map(str::trim) else { continue };
            for path in lines {
                if let Some(id) = module_of(path.trim(), &prefix) {
                    unpushed.entry(id).or_default().insert(hash.to_string());
                }
            }
        }
    }
    Ok(SpaceGit { upstream, uncommitted, unpushed })
}

/// `modules/` relatif à la racine de l’espace, avec la barre finale, en barres obliques comme git l’écrit.
fn modules_prefix(space: &Space) -> String {
    let relative = space.modules_dir();
    let relative = relative.strip_prefix(&space.root).unwrap_or(Path::new("modules"));
    format!("{}/", relative.to_string_lossy().replace('\\', "/"))
}

/// `check` d’un module, résumé pour le tableau de bord : `ok`, et le nombre de problèmes par sorte.
async fn check(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let module: String = arg(args, "module")?;
    let arguments = json!({ "module": module });
    let report = state.port::<dyn crate::kernel::contracts::app::Commands>().tool(state, CHECKER, "check", &arguments).await?;
    let count = |key: &str| report[key].as_array().map_or(0, Vec::len);
    let failed_tests = report["tests"]["failed"].as_array().map_or(0, Vec::len);
    let problems = ["pages", "functions", "files", "webhooks", "schedules", "events", "clients", "migrations", "structure", "runtimeErrors"]
        .iter()
        .map(|key| count(key))
        .sum::<usize>();
    Ok(json!({
        "module": module,
        "ok": report["ok"].as_bool().unwrap_or(false),
        "problems": problems,
        "failedTests": failed_tests,
        "ranTests": report["tests"]["ran"],
        "warnings": count("designWarnings") + count("skillWarnings"),
        "checkedAt": chrono::Utc::now().to_rfc3339(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::clients::testing::{invoke, test_state};

    fn module(space: &Space, id: &str) {
        let dir = space.module_dir(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("module.json"), format!(r#"{{ "name": "{id}", "version": "1.0.0" }}"#)).unwrap();
    }

    #[test]
    fn module_of_reads_the_module_folder() {
        assert_eq!(module_of("modules/suivi/pages/a.tsx", "modules/").as_deref(), Some("suivi"));
        assert_eq!(module_of("skills/a/SKILL.md", "modules/"), None);
        assert_eq!(module_of("modules/", "modules/"), None);
    }

    #[tokio::test]
    async fn counts_unsaved_files_and_unpushed_commits_per_module_in_one_read() {
        let (state, dir) = test_state();
        let space = state.space().unwrap();
        let root = space.root.clone();
        let _ = git::init(&root);
        let identity = ["-c", "user.name=Test", "-c", "user.email=test@example.com"];
        let commit = |message: &str| {
            git::run(&root, &["add", "-A"]).unwrap();
            let mut args = identity.to_vec();
            args.extend(["commit", "-q", "--allow-empty", "-m", message]);
            git::run(&root, &args).unwrap();
        };
        module(&space, "suivi");
        module(&space, "notes");
        commit("départ");

        // Sans dépôt distant : rien n’est « non poussé », on ne le sait pas.
        let first = invoke(&state, "modules.creatorStatus", json!({})).await.unwrap();
        assert_eq!(first["git"]["upstream"], Value::Null, "{first}");
        let row = |value: &Value, id: &str| {
            value["modules"].as_array().unwrap().iter().find(|row| row["module"] == id).unwrap().clone()
        };
        assert_eq!(row(&first, "suivi")["git"], json!({ "uncommitted": 0, "unpushed": null }));

        // Un dépôt distant suivi, puis un commit local sur « suivi » et un fichier non enregistré dans « notes ».
        let remote = dir.path().join("distant.git");
        git::run(dir.path(), &["init", "-q", "--bare", remote.to_str().unwrap()]).unwrap();
        git::run(&root, &["remote", "add", "origin", remote.to_str().unwrap()]).unwrap();
        let branch = git::run(&root, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap();
        git::run(&root, &["push", "-q", "-u", "origin", &branch]).unwrap();
        std::fs::write(space.module_dir("suivi").join("lire.py"), "print(1)\n").unwrap();
        commit("suivi : lire");
        std::fs::write(space.module_dir("notes").join("brouillon.md"), "…").unwrap();

        let second = invoke(&state, "modules.creatorStatus", json!({})).await.unwrap();
        assert!(second["git"]["upstream"].as_str().is_some(), "{second}");
        assert_eq!(row(&second, "suivi")["git"], json!({ "uncommitted": 0, "unpushed": 1 }));
        assert_eq!(row(&second, "notes")["git"], json!({ "uncommitted": 1, "unpushed": 0 }));
        assert_eq!(row(&second, "suivi")["publications"], json!([]));
    }

    #[tokio::test]
    async fn a_space_outside_git_still_lists_its_modules() {
        let (state, _dir) = test_state();
        let space = state.space().unwrap();
        let _ = std::fs::remove_dir_all(space.root.join(".git"));
        module(&space, "suivi");
        let status = invoke(&state, "modules.creatorStatus", json!({})).await.unwrap();
        assert_eq!(status["git"]["repository"], false, "{status}");
        assert_eq!(status["modules"][0]["module"], "suivi");
        assert_eq!(status["modules"][0]["git"], Value::Null);
    }
}
