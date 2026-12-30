//! Architecture hexagonale du cœur (`docs/domaines.md`). `domains/<domaine>.json` dit à quel domaine appartient chaque
//! module de premier niveau. L’essai relit les liens `crate::…` hors essais (un fichier joint par `#[path]` compte avec
//! son parent) et refuse :
//! - un lien direct d’un domaine vers un autre : il passe par le contrat (`<domaine>::api`) ;
//! - un contrat qui cite autre chose que le noyau et d’autres contrats, ou que personne n’enregistre ;
//! - un plus gros cycle plus grand qu’aujourd’hui, et un fichier de plus qui cite Tauri.
//!
//! `remaining` (liens directs encore là), le plafond et la liste de Tauri ne font que baisser. Un lien retiré sort de
//! `remaining` : `ALFRED_BASELINE=write cargo test --lib layering` le fait, et n’ajoute jamais rien.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use crate::loading_ratchet::code;

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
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

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Domain {
    name: String,
    layer: Layer,
    role: String,
    modules: Vec<String>,
    /// Liens directs vers un autre domaine qui restent à couper, « module → module ».
    remaining: Vec<String>,
}

fn domains_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("domains")
}

static DOMAINS: LazyLock<Vec<Domain>> = LazyLock::new(|| {
    let mut files: Vec<PathBuf> = std::fs::read_dir(domains_dir()).unwrap().map(|entry| entry.unwrap().path()).collect();
    files.sort();
    files.iter().map(|file| serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap_or_else(|error| panic!("{} : {error}", file.display()))).collect()
});

/// Les sous-modules comptés à part : on les cite sans prendre leur parent (`space::types`, `<domaine>::api`).
static APART: LazyLock<Vec<(&str, &str)>> =
    LazyLock::new(|| DOMAINS.iter().flat_map(|domain| &domain.modules).filter_map(|module| module.split_once("::")).collect());

/// Le domaine d’un module.
fn home(module: &str) -> &'static Domain {
    DOMAINS.iter().find(|domain| domain.modules.iter().any(|one| one == module)).unwrap_or_else(|| panic!("`{module}` n’est dans aucun fichier de `domains/`"))
}

fn is_contract(module: &str) -> bool {
    module.ends_with("::api")
}

fn allowed(from: &str, to: &str) -> bool {
    let (source, target) = (home(from), home(to));
    if is_contract(from) {
        return target.layer == Layer::Kernel || is_contract(to);
    }
    source.name == target.name
        || match source.layer {
            Layer::Kernel => false,
            Layer::Platform => target.layer == Layer::Kernel,
            Layer::Domain => matches!(target.layer, Layer::Kernel | Layer::Platform) || is_contract(to),
            Layer::Entry => true,
        }
}

/// Modules du plus gros cycle.
const LARGEST_CYCLE: usize = 92;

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
    "pill/publish.rs",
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
        .filter(|module| !["layering", "loading_ratchet", "no_commit_tests"].contains(&module.as_str()))
        .chain(APART.iter().map(|(parent, child)| format!("{parent}::{child}")))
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
    let file = module.replace("::", "/");
    let mut pending = vec![root.join(format!("{file}.rs"))];
    under(&root.join(file), &mut pending);
    // Un sous-module compté à part ne compte pas avec son parent.
    let apart: Vec<PathBuf> = APART.iter().filter(|(parent, _)| *parent == module).map(|(parent, child)| root.join(parent).join(child)).collect();
    let mut seen = BTreeSet::new();
    let mut found = Vec::new();
    while let Some(path) = pending.pop() {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if !name.ends_with(".rs") || name.contains("tests") || apart.iter().any(|one| path.starts_with(one) || path.with_extension("") == *one) || !seen.insert(path.clone()) {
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

/// Le module cité au début de `rest` : son premier segment, ou un sous-module compté à part.
fn named(rest: &str) -> &str {
    let apart = APART.iter().map(|(parent, child)| parent.len() + 2 + child.len()).find(|&end| {
        rest.get(..end).is_some_and(|path| APART.iter().any(|(parent, child)| path == format!("{parent}::{child}")))
            && word(&rest[end..]).is_empty()
    });
    apart.map_or_else(|| word(rest), |end| &rest[..end])
}

/// Premiers segments cités après `crate::`, y compris dans un groupe `crate::{a, b::{c}}`.
fn cited(source: &str) -> Vec<&str> {
    let mut found = Vec::new();
    for rest in source.split("crate::").skip(1) {
        let Some(group) = rest.strip_prefix('{') else {
            found.push(named(rest));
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
                    found.push(named(&group[at..]));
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

fn core() -> Graph {
    graph(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"))
}

#[test]
fn every_module_belongs_to_one_domain() {
    let graph = core();
    let named: Vec<&String> = DOMAINS.iter().flat_map(|domain| &domain.modules).collect();
    let twice: Vec<&&String> = named.iter().filter(|one| named.iter().filter(|other| other == one).count() > 1).collect();
    assert!(twice.is_empty(), "modules rangés deux fois : {twice:?}");
    let orphans: Vec<&String> = graph.keys().filter(|module| !named.contains(module)).collect();
    assert!(orphans.is_empty(), "modules sans domaine : les ranger dans `src-tauri/domains/` : {orphans:?}");
    let gone: Vec<&&String> = named.iter().filter(|module| !graph.contains_key(**module)).collect();
    assert!(gone.is_empty(), "modules disparus, à retirer de `src-tauri/domains/` : {gone:?}");
}

#[test]
fn a_domain_reaches_another_through_its_contract() {
    let mut found: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for (from, links) in &core() {
        for to in links.iter().filter(|to| !allowed(from, to)) {
            found.entry(&home(from).name).or_default().insert(format!("{from} → {to}"));
        }
    }
    let write = std::env::var("ALFRED_BASELINE").is_ok_and(|value| value == "write");
    let (mut added, mut gone) = (Vec::new(), Vec::new());
    for domain in DOMAINS.iter() {
        let now = found.remove(domain.name.as_str()).unwrap_or_default();
        let known: BTreeSet<String> = domain.remaining.iter().cloned().collect();
        added.extend(now.difference(&known).cloned());
        let removed: Vec<String> = known.difference(&now).cloned().collect();
        if write && !removed.is_empty() {
            let left = Domain { remaining: known.intersection(&now).cloned().collect(), ..domain.clone() };
            std::fs::write(domains_dir().join(format!("{}.json", domain.name)), serde_json::to_string_pretty(&left).unwrap() + "\n").unwrap();
        } else {
            gone.extend(removed);
        }
    }
    assert!(added.is_empty(), "lien direct entre domaines : passer par le contrat (`<domaine>::api`, `docs/domaines.md`) :\n{}", added.join("\n"));
    assert!(gone.is_empty(), "liens coupés, à retirer de `remaining` (`ALFRED_BASELINE=write cargo test --lib layering`) :\n{}", gone.join("\n"));
}

/// Un contrat que personne n’enregistre fermerait Alfred à son premier appel.
#[test]
fn every_contract_is_registered() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut missing = Vec::new();
    for domain in DOMAINS.iter().filter(|domain| domain.modules.iter().any(|module| is_contract(module))) {
        let joined = |files: Vec<PathBuf>| files.iter().filter_map(|file| std::fs::read_to_string(file).ok()).map(|source| code(&source)).collect::<Vec<_>>().join("\n");
        let folder = src.join(&domain.name);
        let mut contract = vec![folder.join("api.rs")];
        under(&folder.join("api"), &mut contract);
        let registered = joined(vec![folder.join("provide.rs")]);
        let contract = joined(contract);
        for name in contract.split("pub trait ").skip(1).map(word) {
            if !registered.contains(&format!("provide::<dyn {name}>")) {
                missing.push(format!("{}::api::{name}", domain.name));
            }
        }
    }
    assert!(missing.is_empty(), "contrats à enregistrer dans `provide.rs` (`ports.provide::<dyn X>(…)`) : {missing:?}");
}

#[test]
fn the_largest_cycle_does_not_grow() {
    let size = largest_cycle(&core());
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
