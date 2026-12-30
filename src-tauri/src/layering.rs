//! Architecture hexagonale du cœur (`docs/domaines.md`). Un dossier de `src/` est un domaine ; `domains/<domaine>.json`
//! dit sa couche et son métier. L’essai relit les liens `crate::…` hors essais et refuse :
//! - un fichier hors d’un domaine ;
//! - un lien direct d’un domaine vers un autre : il passe par le contrat (`<domaine>::api`) ;
//! - un contrat qui cite autre chose que le noyau et d’autres contrats, ou que personne n’enregistre ;
//! - une requête SQL hors des fichiers de stockage (`SQL`) ;
//! - une requête sur la table d’un autre domaine ;
//! - un plus gros cycle plus grand qu’aujourd’hui, et un fichier de plus qui cite Tauri.
//!
//! Aucune exception aux liens entre domaines. Le plafond du cycle, la liste de Tauri et celle du SQL ne font que baisser.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use serde::Deserialize;

use crate::loading_ratchet::code;

#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Layer {
    /// Cité par tous, ne cite que lui-même.
    Kernel,
    /// Outils du système, sans métier : ne cite que le noyau.
    Platform,
    Domain,
    /// Ce qui appelle les domaines et les assemble : cite tout, n’est cité par aucun domaine.
    Entry,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Domain {
    name: String,
    layer: Layer,
    role: String,
}

/// Les fichiers de `src/` qui n’appartiennent à aucun domaine : le programme, et les essais qui relisent tout le cœur.
const OUTSIDE: [&str; 6] = ["layering.rs", "lib.rs", "loading_ratchet.baseline.json", "loading_ratchet.rs", "main.rs", "no_commit_tests.rs"];

/// Modules du plus gros cycle, à l’intérieur d’un domaine.
const LARGEST_CYCLE: usize = 15;

/// Les seuls fichiers qui ont le droit de citer Tauri : la coquille, la pastille et `tauri::async_runtime`.
const TAURI: &[&str] = &[
    "agents/codex/mod.rs",
    "agents/codex/shared.rs",
    "agents/opencode/mod.rs",
    "agents/watches.rs",
    "agents/window.rs",
    "entry/app_update.rs",
    "entry/background.rs",
    "entry/notify_command.rs",
    "entry/page_windows.rs",
    "entry/startup.rs",
    "entry/verify.rs",
    "entry/watchman_desktop.rs",
    "kernel/blocking.rs",
    "lib.rs",
    "pill/contents.rs",
    "pill/followup.rs",
    "pill/home_life.rs",
    "pill/icon.rs",
    "pill/mod.rs",
    "pill/publish.rs",
    "pill/shortcut.rs",
    "pill/stage.rs",
    "pill/stage_mac.rs",
    "pill/stage_windows.rs",
    "pill/veil.rs",
    "pill/viewer.rs",
    "pill/windows.rs",
    "platform/webview.rs",
];

/// Les seuls fichiers qui parlent à une base. Une règle appelle leur fonction (`store::load(…)`), elle n’écrit pas de SQL.
const SQL: &[&str] = &[
    "accounts/client_cache.rs",
    "accounts/clients_store.rs",
    "accounts/vault_store.rs",
    "agents/agent_folders_store.rs",
    "agents/agent_missions_store.rs",
    "agents/agent_pages_store.rs",
    "agents/agent_panel_store.rs",
    "agents/agent_roster_store.rs",
    "agents/agent_rules_store.rs",
    "agents/agent_traces.rs",
    "agents/agent_trash_store.rs",
    "agents/agent_undo.rs",
    "agents/conversations_store.rs",
    "agents/delegation_store.rs",
    "agents/task_course.rs",
    "agents/watches_store.rs",
    "ai/learned/model_store.rs",
    "automations/store.rs",
    "automations/supervision_store.rs",
    "automations/timed_store.rs",
    "desk/alarms_store.rs",
    "functions/file_text_store.rs",
    "functions/jobs_store.rs",
    "functions/module_events_store.rs",
    "functions/module_history.rs",
    "functions/module_search.rs",
    "functions/module_semantic_store.rs",
    "functions/schedules_store.rs",
    "functions/states_disk.rs",
    "functions/team_sync_store.rs",
    "functions/webhooks_store.rs",
    "kernel/app_db.rs",
    "kernel/space/database.rs",
    "meetings/identity_store.rs",
    "meetings/scrub_store.rs",
    "meetings/store.rs",
    "pill/contents_store.rs",
    "pill/launch_store.rs",
    "platform/app_backups.rs",
    "skills/grant_store.rs",
    "skills/kept_store.rs",
    "skills/key_store.rs",
    "space/backups_store.rs",
    "space/reorganize_store.rs",
    "space/space_db.rs",
    "studio/mockup_gate_store.rs",
    "studio/trials_store.rs",
    "voice/said.rs",
];

type Graph = BTreeMap<String, BTreeSet<String>>;

static DOMAINS: LazyLock<BTreeMap<String, Domain>> = LazyLock::new(|| {
    std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("domains"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .map(|file| serde_json::from_str::<Domain>(&std::fs::read_to_string(&file).unwrap()).unwrap_or_else(|error| panic!("{} : {error}", file.display())))
        .map(|domain| (domain.name.clone(), domain))
        .collect()
});

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

/// Fichiers sous `dir`.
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

/// Le code hors essais de chaque fichier Rust, par chemin relatif à `src/`.
static SOURCES: LazyLock<BTreeMap<String, String>> = LazyLock::new(|| {
    let mut files = Vec::new();
    under(&root(), &mut files);
    files
        .iter()
        .map(|path| (path.strip_prefix(root()).unwrap().to_string_lossy().replace('\\', "/"), path))
        .filter(|(name, _)| name.ends_with(".rs") && !is_test(name) && (name.contains('/') || name == "lib.rs"))
        .map(|(name, path)| (name, code(&std::fs::read_to_string(path).unwrap())))
        .collect()
});

/// `tests.rs`, `x_tests.rs`, `tests_x.rs`, dossier `tests/`. `function_tests.rs` est le service des tests de fonctions.
fn is_test(file: &str) -> bool {
    let leaf = file.rsplit('/').next().unwrap_or(file);
    leaf != "function_tests.rs" && (leaf.ends_with("tests.rs") || leaf.starts_with("tests_") || file.contains("/tests/"))
}

fn word(text: &str) -> &str {
    let end = text.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(text.len());
    &text[..end]
}

/// Les éléments d’un groupe `{a, b::{c, d}}`, sans ses accolades.
fn items(group: &str) -> Vec<&str> {
    let (mut found, mut depth, mut from) = (Vec::new(), 0, 0);
    for (at, c) in group.char_indices() {
        match c {
            '{' => depth += 1,
            '}' if depth == 0 => {
                found.push(group[from..at].trim());
                break;
            }
            '}' => depth -= 1,
            ',' if depth == 0 => {
                found.push(group[from..at].trim());
                from = at + 1;
            }
            _ => {}
        }
    }
    found.retain(|item| !item.is_empty());
    found
}

/// Les deux premiers segments de chaque chemin cité au début de `path` : (domaine, module).
fn segments(path: &str) -> Vec<(&str, &str)> {
    if let Some(group) = path.strip_prefix('{') {
        return items(group).into_iter().flat_map(segments).collect();
    }
    let domain = word(path);
    match path[domain.len()..].strip_prefix("::") {
        Some(rest) => match rest.strip_prefix('{') {
            Some(group) => items(group).into_iter().map(|item| (domain, word(item))).collect(),
            None => vec![(domain, word(rest))],
        },
        None => vec![(domain, "")],
    }
}

fn cited(source: &str) -> impl Iterator<Item = (&str, &str)> {
    source.split("crate::").skip(1).flat_map(segments).filter(|(domain, _)| DOMAINS.contains_key(*domain))
}

/// `pill/tell.rs` → (`pill`, `tell`) ; la racine du domaine n’a pas de module.
fn place(file: &str) -> (&str, &str) {
    let (domain, rest) = file.split_once('/').unwrap_or((file, ""));
    let module = rest.split('/').next().unwrap_or_default().trim_end_matches(".rs");
    (domain, if module == "mod" { "" } else { module })
}

fn allowed((from, module): (&str, &str), (to, target): (&str, &str)) -> bool {
    let (source, layer) = (DOMAINS[from].layer, DOMAINS[to].layer);
    if module == "api" && source != Layer::Kernel {
        return layer == Layer::Kernel || target == "api";
    }
    from == to
        || match source {
            Layer::Kernel => false,
            Layer::Platform => layer == Layer::Kernel,
            Layer::Domain => matches!(layer, Layer::Kernel | Layer::Platform) || target == "api",
            Layer::Entry => true,
        }
}

#[test]
fn every_file_belongs_to_a_domain() {
    let mut files = Vec::new();
    under(&root(), &mut files);
    let strays: BTreeSet<String> = files
        .iter()
        .map(|path| path.strip_prefix(root()).unwrap().to_string_lossy().replace('\\', "/"))
        .filter(|name| !OUTSIDE.contains(&name.as_str()) && !name.starts_with('.'))
        .filter(|name| !name.contains('/') || !DOMAINS.contains_key(place(name).0))
        .collect();
    assert!(strays.is_empty(), "à ranger dans le dossier d’un domaine (`src-tauri/domains/`) : {strays:?}");
    for domain in DOMAINS.values() {
        assert!(root().join(&domain.name).join("mod.rs").is_file() && !domain.role.is_empty(), "domaine sans dossier ou sans métier : {}", domain.name);
    }
}

#[test]
fn a_domain_reaches_another_through_its_contract() {
    let found: BTreeSet<String> = SOURCES
        .iter()
        .filter(|(file, _)| file.contains('/'))
        .flat_map(|(file, source)| cited(source).filter(|target| !allowed(place(file), *target)).map(move |(domain, module)| format!("{file} → {domain}::{module}")))
        .collect();
    let found: Vec<String> = found.into_iter().collect();
    assert!(found.is_empty(), "lien direct entre domaines : passer par le contrat (`<domaine>::api`, `docs/domaines.md`) :\n{}", found.join("\n"));
}

/// Un contrat que personne n’enregistre fermerait Alfred à son premier appel.
#[test]
fn every_contract_is_registered() {
    let mut missing = Vec::new();
    for domain in DOMAINS.keys() {
        let registered = SOURCES.get(&format!("{domain}/provide.rs")).cloned().unwrap_or_default();
        for (_, contract) in SOURCES.iter().filter(|(file, _)| place(file) == (domain.as_str(), "api")) {
            for name in contract.split("pub trait ").skip(1).map(word) {
                if !registered.contains(&format!("provide::<dyn {name}>")) {
                    missing.push(format!("{domain}::api::{name}"));
                }
            }
        }
    }
    assert!(missing.is_empty(), "contrats à enregistrer dans `provide.rs` (`ports.provide::<dyn X>(…)`) : {missing:?}");
}

/// Les modules d’un même domaine et leurs liens.
fn graph() -> Graph {
    let known: BTreeSet<String> = SOURCES.keys().filter(|file| file.contains('/')).map(|file| place(file)).map(|(domain, module)| format!("{domain}::{module}")).collect();
    let mut graph: Graph = known.iter().map(|module| (module.clone(), BTreeSet::new())).collect();
    for (file, source) in SOURCES.iter().filter(|(file, _)| file.contains('/')) {
        let (domain, module) = place(file);
        let from = format!("{domain}::{module}");
        for (target, inner) in cited(source).filter(|(target, _)| *target == domain) {
            let to = format!("{target}::{inner}");
            let to = if known.contains(&to) { to } else { format!("{target}::") };
            if to != from {
                graph.get_mut(&from).unwrap().insert(to);
            }
        }
    }
    graph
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

#[test]
fn the_largest_cycle_does_not_grow() {
    let graph = graph();
    let reach: BTreeMap<&str, BTreeSet<&str>> = graph.keys().map(|module| (module.as_str(), reached(&graph, module))).collect();
    let cycle = |module: &str| reach[module].iter().copied().filter(|other| *other != module && reach[other].contains(module)).collect::<Vec<_>>();
    let largest = graph.keys().map(|module| cycle(module)).max_by_key(Vec::len).unwrap_or_default();
    assert!(largest.len() < LARGEST_CYCLE, "le plus gros cycle compte {} modules, plafond {LARGEST_CYCLE} : ne pas le relever. {largest:?}", largest.len() + 1);
}

/// Le cœur s’éloigne de la fenêtre : un fichier qui ne cite plus Tauri sort de la liste, aucun n’y entre.
#[test]
fn only_the_listed_files_cite_tauri() {
    let mut found: Vec<String> = SOURCES.iter().filter(|(_, source)| source.contains("tauri::") || source.contains("tauri_plugin_")).map(|(file, _)| file.clone()).collect();
    found.sort();
    assert_eq!(found, TAURI, "Tauri se cite dans la coquille seulement ; retirer de la liste ce qui n’en a plus besoin");
}

/// Le métier ne parle pas à la base au milieu d’une règle : un nouveau besoin va dans un fichier de stockage du domaine.
#[test]
fn only_the_storage_files_speak_sql() {
    const CALLS: [&str; 6] = [".execute(", ".execute_batch(", ".query_row(", ".query_map(", ".prepare(", ".prepare_cached("];
    let found: Vec<&String> = SOURCES.iter().filter(|(_, source)| {
        // Un contrat a aussi son `execute` : `state.port::<dyn CodeMode>().execute(…)`.
        let source = source.replace(">().execute(", "").replace(">().prepare(", "");
        CALLS.iter().any(|call| source.contains(call))
    }).map(|(file, _)| file).collect();
    assert_eq!(found, SQL, "SQL dans un fichier de stockage seulement ; retirer de la liste un fichier qui n’en a plus");
}

/// Les tables que le noyau crée pour un domaine. Les autres tables du noyau servent à tous.
const KERNEL_MADE: [(&str, &str); 3] = [("agent_page_specs", "agents"), ("conversations", "agents"), ("mockup_gates", "studio")];

/// Les requêtes d’un fichier de stockage. `SOURCES` ne les a pas : les textes entre guillemets y sont vides.
fn queries(file: &str) -> String {
    let source = std::fs::read_to_string(root().join(file)).unwrap();
    let shipped = source.split("#[cfg(test)]\nmod ").next().unwrap_or_default();
    shipped.lines().filter(|line| !line.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")
}

/// Une table est à un seul domaine : un autre la lit ou la change par son contrat.
#[test]
fn a_domain_reads_only_its_own_tables() {
    let mut owners: BTreeMap<&str, &str> = KERNEL_MADE.into();
    let texts: Vec<(&str, String)> = SQL.iter().map(|file| (*file, queries(file))).collect();
    for (file, text) in texts.iter().filter(|(file, _)| place(file).0 != "kernel") {
        for rest in text.split("CREATE TABLE IF NOT EXISTS ").skip(1) {
            owners.insert(word(rest), place(file).0);
        }
    }
    assert!(owners.len() > 40, "les tables ne sont plus trouvées : {}", owners.len());
    let found: BTreeSet<String> = texts
        .iter()
        .flat_map(|(file, text)| {
            let owners = &owners;
            ["FROM ", "JOIN ", "INTO ", "UPDATE ", "UPDATE OR IGNORE "].into_iter().flat_map(move |verb| {
                text.split(verb).skip(1).map(word).filter_map(move |table| {
                    let owner = owners.get(table).filter(|owner| **owner != place(file).0)?;
                    Some(format!("{file} touche {table}, qui est à {owner}"))
                })
            })
        })
        .collect();
    assert!(found.is_empty(), "passer par le contrat du domaine :\n{}", found.into_iter().collect::<Vec<_>>().join("\n"));
}
