//! Fonctionnalités d’Alfred qu’un module utilise, pour la section « Fonctionnalités » de sa page de création.
//!
//! Lecture déclarative, en une seule commande par module : son `module.json` (recherche, historique, IA, mémoire…)
//! et son code TypeScript (appels du SDK : `db.query(`, `ai.oneShot(`, `memory.note(`…). Ni processus, ni réseau.
//! Le disque est lu hors des fils d’exécution (`crate::kernel::blocking::run`).

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use std::sync::OnceLock;

use serde::Deserialize;
use serde_json::{json, Value};

use crate::kernel::error::{arg, AppResult};
use crate::space::api::ModuleManifest;
use crate::kernel::state::AppState;

/// Au plus tant de fichiers lus, et tant d’octets par fichier : un module, pas un dépôt entier.
const MAX_FILES: usize = 2000;
const MAX_BYTES: u64 = 1024 * 1024;
/// Au plus tant de fichiers cités par fonctionnalité.
const MAX_CITED: usize = 3;
/// Dossiers jamais lus.
const SKIPPED: &[&str] = &["node_modules", "dist", "build", ".git", ".venv", "__pycache__", "target"];

/// Le catalogue des fonctionnalités, partagé avec le front (`features.ts`) : la seule source. Chaque entrée dit les
/// appels du SDK (`calls`) et les chemins de `module.json` (`manifest`) qui montrent qu’un module l’utilise.
/// `tests/moduleFeatures.test.ts` vérifie qu’il couvre tout le SDK, tout `module.json` et toutes les capacités d’IA.
pub(crate) const CATALOG: &str = include_str!("../../../src/features/modules/page/creation/features.json");

#[derive(Debug, Deserialize)]
struct Catalog {
    features: Vec<Feature>,
}

#[derive(Debug, Deserialize)]
struct Feature {
    id: String,
    /// Un appel compte s’il n’est pas précédé d’une lettre, d’un chiffre, de `_`, de `$` ou d’un point
    /// (`window.history.back(` ne compte pas).
    #[serde(default)]
    calls: Vec<String>,
    /// `a.b` descend dans un objet, `a.*` prend ses clés, `a[champ=valeur]` garde les éléments qui ont cette valeur.
    #[serde(default)]
    manifest: Vec<String>,
    /// Toujours là (l’agent du module) : rien à détecter.
    #[serde(default)]
    #[cfg_attr(not(test), allow(dead_code))]
    always: bool,
}

fn catalog() -> &'static Catalog {
    static CATALOG_CELL: OnceLock<Catalog> = OnceLock::new();
    CATALOG_CELL.get_or_init(|| serde_json::from_str(CATALOG).expect("features.json se lit"))
}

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
    for (id, files) in crate::kernel::blocking::run(|| scan(&dir)) {
        found.entry(id).or_default().1.extend(files);
    }
    let features: serde_json::Map<String, Value> = found
        .into_iter()
        .map(|(id, (manifest, files))| (id.to_string(), json!({ "manifest": manifest, "files": files })))
        .collect();
    Ok(json!({ "features": features }))
}

/// Ce que `module.json` déclare, fonctionnalité par fonctionnalité, avec un libellé court par élément. Le manifeste
/// lu compte aussi ce que son skill lui ajoute (fonctions, outils en ligne de commande).
fn declared(manifest: &ModuleManifest) -> Vec<(&'static str, Vec<String>)> {
    let value = serde_json::to_value(manifest).unwrap_or(Value::Null);
    catalog()
        .features
        .iter()
        .filter_map(|feature| {
            let mut labels: Vec<String> = Vec::new();
            for path in &feature.manifest {
                for label in labels_at(&value, path) {
                    if !labels.contains(&label) {
                        labels.push(label);
                    }
                }
            }
            (!labels.is_empty()).then_some((feature.id.as_str(), labels))
        })
        .collect()
}

/// Les éléments que `path` désigne dans le manifeste, un libellé par élément (vide si l’élément n’en a pas : il
/// compte quand même, comme une mémoire déclarée sans phrase d’aide).
fn labels_at(manifest: &Value, path: &str) -> Vec<String> {
    let mut current = manifest;
    let mut segments = path.split('.').peekable();
    while let Some(segment) = segments.next() {
        if segment == "*" {
            return current.as_object().map(|map| map.keys().cloned().collect()).unwrap_or_default();
        }
        let (name, filter) = match segment.split_once('[') {
            Some((name, rest)) => (name, rest.trim_end_matches(']').split_once('=')),
            None => (segment, None),
        };
        let Some(next) = current.get(name) else { return Vec::new() };
        current = next;
        if segments.peek().is_none() {
            return match current {
                Value::Array(items) => items
                    .iter()
                    .filter(|item| filter.is_none_or(|(key, wanted)| match item.get(key) {
                        Some(Value::Bool(value)) => value.to_string() == wanted,
                        value => value.and_then(Value::as_str) == Some(wanted),
                    }))
                    .map(label_of)
                    .collect(),
                Value::Null => Vec::new(),
                Value::String(text) if text.is_empty() => Vec::new(),
                other => vec![label_of(other)],
            };
        }
    }
    Vec::new()
}

/// Libellé court d’un élément : le texte lui-même, ou le premier champ parlant d’un objet.
fn label_of(item: &Value) -> String {
    if let Some(text) = item.as_str() {
        return text.to_string();
    }
    ["label", "id", "event", "module", "help", "capability"]
        .iter()
        .filter_map(|key| item.get(key).and_then(Value::as_str))
        .find(|text| !text.is_empty())
        .unwrap_or_default()
        .to_string()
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
            for feature in &catalog().features {
                if feature.calls.iter().any(|call| calls_sdk(&text, call)) {
                    let files = found.entry(feature.id.as_str()).or_default();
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
    use crate::accounts::clients::testing::{invoke, test_state};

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

    #[test]
    fn every_feature_of_the_catalog_is_detectable_once() {
        let mut seen = std::collections::HashSet::new();
        for feature in &catalog().features {
            assert!(seen.insert(feature.id.as_str()), "{} apparaît deux fois dans features.json", feature.id);
            assert!(
                feature.always || !feature.calls.is_empty() || !feature.manifest.is_empty(),
                "{} : ni appel du SDK, ni chemin de module.json, ni « always » dans features.json",
                feature.id
            );
        }
    }

    #[test]
    fn manifest_paths_read_keys_filters_and_objects() {
        let manifest = json!({
            "cli": { "gh": {}, "jq": {} },
            "functions": [{ "id": "lire", "runtime": "python" }, { "id": "ecrire" }],
            "ai": [{ "capability": "ocr" }, { "capability": "llm", "label": "Résumer" }],
            "memory": {},
            "skill": "",
        });
        assert_eq!(labels_at(&manifest, "cli.*"), ["gh", "jq"]);
        assert_eq!(labels_at(&manifest, "functions[runtime=python]"), ["lire"]);
        assert_eq!(labels_at(&manifest, "ai[capability=llm]"), ["Résumer"]);
        assert_eq!(labels_at(&manifest, "ai[capability=ocr]"), ["ocr"]);
        let drafts = json!({ "functions": [{ "id": "envoyer" }, { "id": "creer-brouillon", "draft": true }] });
        assert_eq!(labels_at(&drafts, "functions[draft=true]"), ["creer-brouillon"]);
        assert_eq!(labels_at(&manifest, "memory"), [""]);
        assert!(labels_at(&manifest, "skill").is_empty());
        assert!(labels_at(&manifest, "sync.tables").is_empty());
    }

    #[tokio::test]
    async fn an_unknown_module_is_an_error() {
        let (state, _dir) = test_state();
        assert!(invoke(&state, "modules.features", json!({ "module": "absent" })).await.is_err());
    }
}
