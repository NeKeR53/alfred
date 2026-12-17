//! Fonctionnalités d’Alfred qu’un module utilise, pour la section « Fonctionnalités » de sa page de création.
//!
//! Lecture déclarative, en une seule commande par module : son `module.json` (recherche, historique, IA, mémoire…)
//! et son code TypeScript (appels du SDK : `db.query(`, `ai.oneShot(`, `memory.note(`…). Ni processus, ni réseau.
//! Le disque est lu hors des fils d’exécution (`crate::blocking::run`).

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use serde_json::{json, Value};

use crate::error::{arg, AppResult};
use crate::scripts::Runtime;
use crate::space::ModuleManifest;
use crate::state::AppState;

/// Au plus tant de fichiers lus, et tant d’octets par fichier : un module, pas un dépôt entier.
const MAX_FILES: usize = 2000;
const MAX_BYTES: u64 = 1024 * 1024;
/// Au plus tant de fichiers cités par fonctionnalité.
const MAX_CITED: usize = 3;
/// Dossiers jamais lus.
const SKIPPED: &[&str] = &["node_modules", "dist", "build", ".git", ".venv", "__pycache__", "target"];

/// Appels du SDK qui disent qu’un module utilise une fonctionnalité. Un appel compte s’il n’est pas précédé d’une
/// lettre, d’un chiffre, de `_`, de `$` ou d’un point (`window.history.back(` ne compte pas).
const CODE: &[(&str, &[&str])] = &[
    ("db", &["db.query(", "db.execute("]),
    ("states", &["useAlfredState(", "states.get(", "states.set(", "states.refresh("]),
    ("files", &["files.", "useFileDrop(", "folders."]),
    ("documents", &["documents."]),
    ("git", &["git.repositories(", "git.status(", "git.log(", "git.diff(", "git.commit(", "git.pull(", "git.push(", "git.clone("]),
    ("history", &["history.list(", "history.revert("]),
    ("search", &["search.query("]),
    ("semantic", &["semantic.search("]),
    ("memory", &["memory.note(", "memory.addFile("]),
    ("llm", &["ai.oneShot("]),
    ("decide", &["ai.decide(", "decide("]),
    ("agent", &["ai.startAgent(", "ai.watch(", "ai.sendToAgent("]),
    ("voice", &["voice.speak(", "voice.startListening("]),
    ("vision", &["vision.describe(", "vision.ask(", "documents.ocr("]),
    ("meetings", &["meetings.", "useMeetingsLive("]),
    ("clients", &["client("]),
    ("secrets", &["secrets."]),
    ("jobs", &["jobs.start("]),
    ("automations", &["automations.trigger("]),
    ("events", &["events.publish("]),
    ("notifications", &["shell.notify(", "badge."]),
    ("cli", &["cli("]),
    ("commands", &["commands.run("]),
    ("python", &["python.", "usePythonObject(", "usePythonChannel("]),
];

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    match command {
        "modules.features" => Some(features(state, args)),
        _ => None,
    }
}

/// `{ features: { <id>: { manifest: [libellés], files: [chemins] } } }` : seulement les fonctionnalités utilisées.
fn features(state: &AppState, args: &Value) -> AppResult<Value> {
    let module: String = arg(args, "module")?;
    let space = state.space()?;
    let manifest = space.module(&module)?;
    let dir = space.module_dir(&module);
    let mut found: BTreeMap<&'static str, (Vec<String>, Vec<String>)> = BTreeMap::new();
    for (id, labels) in declared(&manifest) {
        found.entry(id).or_default().0.extend(labels);
    }
    for (id, files) in crate::blocking::run(|| scan(&dir)) {
        found.entry(id).or_default().1.extend(files);
    }
    let features: serde_json::Map<String, Value> = found
        .into_iter()
        .map(|(id, (manifest, files))| (id.to_string(), json!({ "manifest": manifest, "files": files })))
        .collect();
    Ok(json!({ "features": features }))
}

/// Ce que `module.json` déclare, fonctionnalité par fonctionnalité, avec un libellé court par élément.
fn declared(manifest: &ModuleManifest) -> Vec<(&'static str, Vec<String>)> {
    let mut out: Vec<(&'static str, Vec<String>)> = Vec::new();
    let mut push = |id: &'static str, labels: Vec<String>| {
        if !labels.is_empty() {
            out.push((id, labels));
        }
    };
    let ai = |capabilities: &[&str]| -> Vec<String> {
        manifest
            .ai
            .iter()
            .filter(|need| capabilities.contains(&need.capability.as_str()))
            .map(|need| if need.label.is_empty() { need.capability.clone() } else { need.label.clone() })
            .collect()
    };
    let mut states: Vec<String> = manifest.states.iter().map(|state| state.id.clone()).collect();
    states.extend(manifest.entities.iter().map(|entity| entity.id.clone()));
    push("states", states);
    push("history", manifest.history.clone());
    push("sync", manifest.sync.tables.clone());
    push("search", manifest.search.iter().map(|index| index.id.clone()).collect());
    let mut semantic: Vec<String> = manifest.semantic.iter().map(|index| index.id.clone()).collect();
    semantic.extend(ai(&["embeddings"]));
    push("semantic", semantic);
    // Mémoire déclarée sans phrase d’aide : un libellé vide, la fonctionnalité compte quand même.
    push("memory", manifest.memory.iter().map(|memory| memory.help.clone()).collect());
    push("llm", ai(&["llm"]));
    push("decide", ai(&["decisions"]));
    push("voice", ai(&["speech", "transcription"]));
    push("vision", ai(&["ocr", "vision"]));
    push("meetings", ai(&["diarization"]));
    push("clients", manifest.clients.iter().map(|client| client.label.clone()).collect());
    push("webhooks", manifest.webhooks.iter().map(|webhook| webhook.id.clone()).collect());
    push("schedules", manifest.schedules.iter().map(|schedule| schedule.id.clone()).collect());
    let mut events: Vec<String> = manifest.events.publishes.iter().map(|event| event.id.clone()).collect();
    events.extend(manifest.events.subscribes.iter().map(|subscription| subscription.event.clone()));
    push("events", events);
    push("cli", manifest.cli.keys().cloned().collect());
    let mut python = manifest.python.requirements.clone();
    python.extend(
        manifest
            .functions
            .iter()
            .filter(|function| function.runtime == Runtime::Python)
            .map(|function| function.id.clone()),
    );
    push("python", python);
    let mut skills: Vec<String> = manifest.skill.iter().cloned().collect();
    skills.extend(manifest.skills.iter().filter(|skill| Some(*skill) != manifest.skill.as_ref()).cloned());
    push("skills", skills);
    push("requires", manifest.requires.iter().map(|requirement| requirement.module.clone()).collect());
    out
}

/// Fichiers TypeScript et JavaScript du module qui appellent chaque fonctionnalité du SDK.
fn scan(dir: &Path) -> BTreeMap<&'static str, Vec<String>> {
    let mut found: BTreeMap<&'static str, Vec<String>> = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    let mut read = 0;
    while let Some(folder) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                if !SKIPPED.contains(&name.as_str()) && !name.starts_with('.') {
                    stack.push(path);
                }
                continue;
            }
            let code = [".ts", ".tsx", ".js", ".jsx", ".mjs"].iter().any(|ext| name.ends_with(ext));
            if !code || name.ends_with(".d.ts") || read >= MAX_FILES {
                continue;
            }
            if entry.metadata().map(|meta| meta.len() > MAX_BYTES).unwrap_or(true) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            read += 1;
            let relative = path.strip_prefix(dir).unwrap_or(&path).to_string_lossy().replace('\\', "/");
            for (id, calls) in CODE {
                if calls.iter().any(|call| calls_sdk(&text, call)) {
                    let files = found.entry(id).or_default();
                    if files.len() < MAX_CITED {
                        files.push(relative.clone());
                    }
                }
            }
        }
    }
    for files in found.values_mut() {
        files.sort();
    }
    found
}

/// `call` apparaît dans `text` sans être la fin d’un autre nom (`mydb.query(`, `window.history.list(`).
fn calls_sdk(text: &str, call: &str) -> bool {
    text.match_indices(call).any(|(at, _)| {
        text[..at].chars().next_back().is_none_or(|before| !(before.is_alphanumeric() || "_$.".contains(before)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clients::testing::{invoke, test_state};

    #[test]
    fn a_call_counts_only_as_a_whole_name() {
        assert!(calls_sdk("await db.query(\"select 1\")", "db.query("));
        assert!(!calls_sdk("mydb.query(x)", "db.query("));
        assert!(!calls_sdk("window.history.list()", "history.list("));
        assert!(calls_sdk("const r = client(\"gh\")", "client("));
        assert!(!calls_sdk("httpClient(\"gh\")", "client("));
    }

    #[tokio::test]
    async fn reads_the_manifest_and_the_code_of_one_module() {
        let (state, _dir) = test_state();
        let space = state.space().unwrap();
        let dir = space.module_dir("courrier");
        std::fs::create_dir_all(dir.join("pages")).unwrap();
        std::fs::create_dir_all(dir.join("node_modules/x")).unwrap();
        std::fs::write(
            dir.join("module.json"),
            r#"{ "name": "Courrier", "version": "1.0.0",
                 "memory": { "help": "Les contacts importants." },
                 "ai": [{ "capability": "llm", "label": "Résumer les messages" }],
                 "schedules": [{ "id": "releve", "function": "lire", "everyMinutes": 15 }],
                 "history": ["messages"] }"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("pages/Boite.tsx"),
            "import { db, ai } from \"@alfred/sdk\";\nawait db.query(\"select 1\");\nawait ai.oneShot({});\n",
        )
        .unwrap();
        // Une dépendance n’est pas le code du module.
        std::fs::write(dir.join("node_modules/x/index.js"), "memory.note({})").unwrap();

        let read = invoke(&state, "modules.features", json!({ "module": "courrier" })).await.unwrap();
        let features = &read["features"];
        assert_eq!(features["memory"]["manifest"], json!(["Les contacts importants."]), "{read}");
        assert_eq!(features["memory"]["files"], json!([]), "{read}");
        assert_eq!(features["llm"], json!({ "manifest": ["Résumer les messages"], "files": ["pages/Boite.tsx"] }));
        assert_eq!(features["db"], json!({ "manifest": [], "files": ["pages/Boite.tsx"] }));
        assert_eq!(features["schedules"]["manifest"], json!(["releve"]));
        assert_eq!(features["history"]["manifest"], json!(["messages"]));
        assert!(features.get("search").is_none(), "{read}");
        assert!(features.get("voice").is_none(), "{read}");
    }

    #[tokio::test]
    async fn an_unknown_module_is_an_error() {
        let (state, _dir) = test_state();
        assert!(invoke(&state, "modules.features", json!({ "module": "absent" })).await.is_err());
    }
}
