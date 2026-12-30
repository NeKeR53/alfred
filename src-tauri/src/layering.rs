//! Sens des dépendances du cœur. Relit les liens `crate::…` hors essais, module de premier niveau par module (un
//! fichier joint par `#[path]` compte avec son parent), et refuse :
//! - un lien nouveau d’un module de base vers le reste du cœur ;
//! - un plus gros cycle plus grand qu’aujourd’hui ;
//! - un fichier de plus qui cite Tauri.
//!
//! La liste et le plafond ne font que baisser.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::loading_ratchet::code;

/// Les modules que tous les autres peuvent citer sans entraîner un domaine avec eux.
const BASE: [&str; 10] = ["app_db", "best_effort", "blocking", "busy", "error", "events", "held", "i18n", "parts", "state"];

/// Les liens qui sortent encore de la base : le type `Space`, que l’état porte.
const TOLERATED: [(&str, &str); 1] = [("state", "space")];

/// Modules du plus gros cycle.
const LARGEST_CYCLE: usize = 102;

/// Les seuls fichiers qui ont le droit de citer Tauri : la coquille, la pastille et `tauri::async_runtime`.
const TAURI: &[&str] = &[
    "agents/codex/mod.rs",
    "agents/codex/shared.rs",
    "agents/opencode/mod.rs",
    "agents/watches.rs",
    "agents/window.rs",
    "app_update.rs",
    "background.rs",
    "blocking.rs",
    "lib.rs",
    "notify_command.rs",
    "page_windows.rs",
    "pill/contents.rs",
    "pill/followup.rs",
    "pill/home_life.rs",
    "pill/icon.rs",
    "pill/mod.rs",
    "pill/shortcut.rs",
    "pill/stage.rs",
    "pill/stage_mac.rs",
    "pill/stage_windows.rs",
    "pill/veil.rs",
    "pill/viewer.rs",
    "pill/windows.rs",
    "startup.rs",
    "verify.rs",
    "watchman_desktop.rs",
    "webview.rs",
];

type Graph = BTreeMap<String, BTreeSet<String>>;

/// `mod x;` de `lib.rs` hors essais.
fn modules(lib: &str) -> Vec<String> {
    code(lib)
        .lines()
        .filter_map(|line| line.trim().trim_start_matches("pub ").strip_prefix("mod ")?.strip_suffix(';').map(str::to_string))
        .collect()
}

/// Fichiers Rust hors essais sous `dir`.
fn under(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            under(&path, found);
        } else {
            found.push(path);
        }
    }
}

/// Le source hors essais de chaque fichier d’un module.
fn sources(root: &Path, module: &str) -> Vec<String> {
    let mut pending = vec![root.join(format!("{module}.rs"))];
    under(&root.join(module), &mut pending);
    let mut seen = BTreeSet::new();
    let mut found = Vec::new();
    while let Some(path) = pending.pop() {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if !name.ends_with(".rs") || name.contains("tests") || !seen.insert(path.clone()) {
            continue;
        }
        let Ok(source) = std::fs::read_to_string(&path) else { continue };
        for joined in source.split("#[path = \"").skip(1).filter_map(|rest| rest.split('"').next()) {
            pending.push(path.parent().unwrap().join(joined));
        }
        found.push(code(&source));
    }
    found
}

fn word(text: &str) -> &str {
    let end = text.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(text.len());
    &text[..end]
}

/// Premiers segments cités après `crate::`, y compris dans un groupe `crate::{a, b::{c}}`.
fn cited(source: &str) -> Vec<&str> {
    let mut found = Vec::new();
    for rest in source.split("crate::").skip(1) {
        let Some(group) = rest.strip_prefix('{') else {
            found.push(word(rest));
            continue;
        };
        let (mut depth, mut start) = (0, true);
        for (at, c) in group.char_indices() {
            match c {
                '{' => depth += 1,
                '}' if depth == 0 => break,
                '}' => depth -= 1,
                ',' if depth == 0 => start = true,
                c if start && !c.is_whitespace() => {
                    found.push(word(&group[at..]));
                    start = false;
                }
                _ => {}
            }
        }
    }
    found
}

fn graph(root: &Path) -> Graph {
    let modules = modules(&std::fs::read_to_string(root.join("lib.rs")).unwrap());
    let known: BTreeSet<&str> = modules.iter().map(String::as_str).collect();
    modules
        .iter()
        .map(|module| {
            let links = sources(root, module)
                .iter()
                .flat_map(|source| cited(source).into_iter().map(str::to_string).collect::<Vec<_>>())
                .filter(|target| target != module && known.contains(target.as_str()))
                .collect();
            (module.clone(), links)
        })
        .collect()
}

fn reached<'a>(graph: &'a Graph, from: &'a str) -> BTreeSet<&'a str> {
    let (mut seen, mut pending) = (BTreeSet::new(), vec![from]);
    while let Some(module) = pending.pop() {
        for next in graph.get(module).into_iter().flatten() {
            if seen.insert(next.as_str()) {
                pending.push(next);
            }
        }
    }
    seen
}

fn largest_cycle(graph: &Graph) -> usize {
    let reach: BTreeMap<&str, BTreeSet<&str>> = graph.keys().map(|module| (module.as_str(), reached(graph, module))).collect();
    reach
        .iter()
        .map(|(module, others)| others.iter().filter(|other| *other != module && reach[*other].contains(module)).count() + 1)
        .max()
        .unwrap_or(0)
}

#[test]
fn base_modules_do_not_cite_the_rest_of_the_core() {
    let graph = graph(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"));
    let found: BTreeSet<(&str, &str)> = BASE
        .iter()
        .flat_map(|base| graph[*base].iter().filter(|target| !BASE.contains(&target.as_str())).map(move |target| (*base, target.as_str())))
        .collect();
    assert_eq!(found, BTreeSet::from(TOLERATED), "un module de base cite un domaine : inverser le lien (`assembly.rs`, `parts.rs`)");
}

#[test]
fn the_largest_cycle_does_not_grow() {
    let size = largest_cycle(&graph(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src")));
    assert!(size <= LARGEST_CYCLE, "le plus gros cycle compte {size} modules, plafond {LARGEST_CYCLE} : ne pas le relever");
}

/// Le cœur s’éloigne de la fenêtre : un fichier qui ne cite plus Tauri sort de la liste, aucun n’y entre.
#[test]
fn only_the_listed_files_cite_tauri() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    under(&root, &mut files);
    let mut found: Vec<String> = files
        .iter()
        .filter(|path| {
            let name = path.strip_prefix(&root).unwrap().to_string_lossy();
            name.ends_with(".rs") && !name.contains("tests") && name != "loading_ratchet.rs"
        })
        .filter(|path| {
            let source = code(&std::fs::read_to_string(path).unwrap());
            source.contains("tauri::") || source.contains("tauri_plugin_")
        })
        .map(|path| path.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/"))
        .collect();
    found.sort();
    assert_eq!(found, TAURI, "Tauri se cite dans la coquille seulement ; retirer de la liste ce qui n’en a plus besoin");
}
