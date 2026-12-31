//! Architecture hexagonale du cœur (`docs/domaines.md`). Un dossier de `src/` est un domaine ; `domains/<domaine>.json`
//! dit sa couche, son métier et les domaines dont il se sert (`uses`). L’essai relit le code hors essais et refuse :
//! - un fichier hors d’un domaine, ou de plus de 1 000 lignes ;
//! - un lien direct d’un domaine vers un autre : il passe par le contrat (`<domaine>::api`) ;
//! - un domaine cité sans être dans `uses`, et un cercle entre domaines ;
//! - un contrat qui cite autre chose que le noyau et d’autres contrats, que personne n’enregistre ou que personne ne demande ;
//! - la technique (base, disque, réseau, programme, fenêtre, système) hors de `<domaine>/adapters/` ;
//! - un adaptateur qui demande un contrat, annonce un événement ou choisit une phrase pour l’utilisateur : il ne décide rien ;
//! - une requête sur la table d’un autre domaine ;
//! - un plus gros cycle plus grand qu’aujourd’hui à l’intérieur d’un domaine.
//!
//! Aucune exception.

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
    /// Les domaines dont il cite le contrat. Sans cercle : le premier appelé ne connaît pas ceux qui l’appellent.
    #[serde(default)]
    uses: BTreeSet<String>,
}


/// Les fichiers de `src/` qui n’appartiennent à aucun domaine : le programme, et les essais qui relisent tout le cœur.
const OUTSIDE: [&str; 6] = ["layering.rs", "lib.rs", "loading_ratchet.baseline.json", "loading_ratchet.rs", "main.rs", "no_commit_tests.rs"];

/// Modules du plus gros cycle, à l’intérieur d’un domaine. Mesure du 2026-12-31, avec les chemins `super::` : avant, la
/// mesure ne les voyait pas et disait 15.
const LARGEST_CYCLE: usize = 23;

/// Un fichier plus long porte plusieurs sujets : il se coupe. Hors essais et code généré.
const LONGEST: usize = 1000;

/// Ce qui touche au monde. Un domaine ne l’écrit que dans `adapters/`.
const TECHNIQUE: [&str; 63] = [
    "fs::", "File::open(", "File::create(", "OpenOptions", ".exists()", ".is_file()", ".is_dir()", ".canonicalize()", ".metadata()", "env::var", "env::temp_dir", "env::home_dir",
    "Command::new", "process::Command", "process::Child", "process::Stdio", "reqwest::", "TcpStream", "TcpListener",
    "tauri::", "tauri_plugin_", "cpal::", "objc2", "windows::", "platform::", "kernel::adapters::",
    ".execute(", ".execute_batch(", ".query_row(", ".query_map(", ".prepare(", ".prepare_cached(", "Connection::open",
    "rusqlite::", "windows_sys::", "winreg::", "keyring::", "trash::delete", "arboard::", "notify::", "notify_rust::", "axum::", "rustls::",
    "rustls_native_certs::", "tokio_rustls::", "tokio_tungstenite::", "reqwest013::", "llamavl_sys::", "transcribe_cpp::", "qwentts_sys::",
    "laya_tete::", "candle_core::", "candle_nn::", "candle_transformers::", "tokenizers::", "hf_hub::", "ort::", "oar_ocr::", "tantivy::", "libc::",
    "rfd::", "WavReader::open", "WavWriter::create",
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
        .map(|(name, path)| (name, code(&only_shipped(&std::fs::read_to_string(path).unwrap()))))
        .collect()
});

/// `#[cfg(all(test, unix))]` est un essai comme un autre.
fn only_shipped(source: &str) -> String {
    let mut parts = source.split("#[cfg(all(test, ");
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        out.push_str("#[cfg(test)]");
        out.push_str(part.split_once(")]").map_or("", |(_, rest)| rest));
    }
    out
}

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

/// Un contrat que personne n’enregistre fermerait Alfred à son premier appel. Le domaine qui le déclare le tient, ou un
/// domaine d’au-dessus : l’enregistrement est dans l’un des `provide.rs`. Deux contrats du même nom : deux enregistrements.
#[test]
fn every_contract_is_registered() {
    let registered: String = SOURCES.iter().filter(|(file, _)| file.ends_with("/provide.rs")).map(|(_, source)| source.as_str()).collect();
    let mut declared: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (file, contract) in SOURCES.iter().filter(|(file, _)| place(file).1 == "api" || file.starts_with("kernel/contracts")) {
        for name in contract.split("pub trait ").skip(1).map(word) {
            declared.entry(name).or_default().push(place(file).0);
        }
    }
    assert!(declared.len() > 60, "les contrats ne sont plus trouvés : {}", declared.len());
    let missing: Vec<_> = declared
        .iter()
        .filter(|(name, domains)| {
            let held = |verb: &str| ["", "api::"].iter().map(|path| registered.matches(&format!("{verb}::<dyn {path}{name}>")).count()).sum::<usize>();
            held("provide") + held("join").min(1) < domains.len()
        })
        .collect();
    assert!(missing.is_empty(), "contrats à enregistrer dans un `provide.rs` (`ports.provide::<dyn X>(…)`, ou `ports.join::<dyn X>(…)` si plusieurs domaines le tiennent) : {missing:?}");
}

/// Un contrat que personne ne demande est du code mort : le compilateur ne le voit pas, son enregistrement le garde.
#[test]
fn every_contract_is_asked_for() {
    let users: Vec<&str> = SOURCES.iter().filter(|(file, _)| !file.ends_with("/provide.rs")).map(|(_, source)| source.as_str()).collect();
    let asked = |name: &str| {
        users.iter().any(|source| source.split("dyn ").skip(1).any(|path| {
            let path = &path[..path.find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != ':').unwrap_or(path.len())];
            path.rsplit("::").next() == Some(name)
        }))
    };
    let contracts = SOURCES.iter().filter(|(file, _)| place(file).1 == "api" || file.starts_with("kernel/contracts"));
    let idle = contracts.flat_map(|(file, source)| source.split("pub trait ").skip(1).map(word).filter(|name| !asked(name)).map(move |name| format!("{file} : {name}")));
    none(idle, "contrat que personne ne demande : à retirer");
}

/// Les modules du même domaine cités par un chemin `super::`.
fn neighbours<'a>(file: &'a str, source: &'a str) -> Vec<&'a str> {
    let mut here: Vec<&str> = file.trim_end_matches(".rs").split('/').collect();
    if here.last() == Some(&"mod") {
        here.pop();
    }
    let starts = source.match_indices("super::").filter(|(at, _)| !source[..*at].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == ':'));
    starts
        .flat_map(|(at, _)| {
            let (mut path, mut up) = (&source[at..], 0);
            while let Some(rest) = path.strip_prefix("super::") {
                (path, up) = (rest, up + 1);
            }
            match here.get(1).filter(|_| here.len() > up + 1) {
                Some(module) => vec![*module],
                None => segments(path).into_iter().map(|(module, _)| module).collect(),
            }
        })
        .collect()
}

/// Les modules d’un même domaine et leurs liens, sans les adaptateurs : le métier les appelle, ils ne décident rien.
fn graph() -> Graph {
    let known: BTreeSet<String> = SOURCES.keys().filter(|file| file.contains('/') && !adapter(file)).map(|file| place(file)).map(|(domain, module)| format!("{domain}::{module}")).collect();
    let mut graph: Graph = known.iter().map(|module| (module.clone(), BTreeSet::new())).collect();
    for (file, source) in SOURCES.iter().filter(|(file, _)| file.contains('/') && !adapter(file)) {
        let (domain, module) = place(file);
        let from = format!("{domain}::{module}");
        let inside = cited(source).filter(|(target, _)| *target == domain).map(|(_, inner)| inner).chain(neighbours(file, source));
        for inner in inside.filter(|inner| *inner != "adapters") {
            let to = format!("{domain}::{inner}");
            let to = if known.contains(&to) { to } else { format!("{domain}::") };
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

fn adapter(file: &str) -> bool {
    file.split('/').nth(1) == Some("adapters")
}

fn generated(file: &str) -> bool {
    file.ends_with("/generated.rs")
}

/// Une technique citée, avec un mot entier devant : `offs::` n’est pas `fs::`.
fn touches(source: &str, call: &str) -> bool {
    source.match_indices(call).any(|(at, _)| !call.starts_with(|c: char| c.is_ascii_alphabetic()) || !source[..at].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
}

/// Le métier et le noyau. `platform` et `entry` sont faits de technique.
fn business() -> impl Iterator<Item = (&'static String, &'static String)> {
    SOURCES.iter().filter(|(file, _)| file.contains('/') && matches!(DOMAINS[place(file).0].layer, Layer::Domain | Layer::Kernel) && !generated(file))
}

/// Rien n’est toléré : le message donne la règle et chaque écart.
fn none(found: impl Iterator<Item = String>, rule: &str) {
    let found: BTreeSet<String> = found.collect();
    assert!(found.is_empty(), "{rule} :
{found:#?}");
}

/// Le métier ne touche pas au monde au milieu d’une règle : il appelle une fonction d’`adapters/`, nommée par l’intention.
#[test]
fn the_technique_lives_in_the_adapters() {
    let mixed = business().filter(|(file, _)| !adapter(file)).filter(|(_, source)| {
        // Un contrat a aussi son `execute` : `state.port::<dyn CodeMode>().execute(…)`.
        // `axum::http` : les types d’une requête, sans serveur.
        let source = source.replace(">().execute(", "").replace(">().prepare(", "").replace("axum::http::", "");
        TECHNIQUE.iter().any(|call| touches(&source, call))
    });
    none(mixed.map(|(file, _)| file.clone()), "la technique va dans `<domaine>/adapters/` (`docs/domaines.md`, « Le métier et la technique »)");
}

/// Un adaptateur exécute. Demander un autre domaine ou annoncer un fait est une décision : elle revient à qui l’appelle.
#[test]
fn an_adapter_decides_nothing() {
    let deciding = business().filter(|(file, source)| adapter(file) && [".port::<", "plugs()", ".emit(", ".emit_to("].iter().any(|call| touches(source, call)));
    none(deciding.map(|(file, _)| file.clone()), "un adaptateur ne demande aucun contrat et n’annonce rien : l’appelant le fait");
}

/// L’adaptateur rend une cause ; le métier choisit la phrase. Le noyau traduit lui-même les erreurs de la base.
#[test]
fn an_adapter_speaks_to_nobody() {
    let says = |source: &str| {
        source.contains(concat!("i18n", "::fr("))
            || source.split(concat!("App", "Error::")).skip(1).any(|call| {
                let call = call[word(call).len()..].strip_prefix('(').unwrap_or_default();
                call.trim_start().trim_start_matches(concat!("format", "!(")).trim_start().starts_with('\x22')
            })
    };
    let speaking = business().filter(|(file, source)| adapter(file) && DOMAINS[place(file).0].layer == Layer::Domain && says(source));
    none(speaking.map(|(file, _)| file.clone()), "une phrase pour l’utilisateur se choisit dans le métier : l’adaptateur rend une cause");
}

#[test]
fn no_file_is_too_long() {
    let long = SOURCES.iter().filter(|(file, source)| file.contains('/') && !generated(file) && source.lines().count() > LONGEST);
    none(long.map(|(file, _)| file.clone()), "plus de 1 000 lignes : un fichier par sujet");
}

/// Un domaine se sert de ceux d’en dessous, jamais de ceux qui se servent de lui. Le besoin inverse est un contrat que le
/// domaine déclare dans son propre `api.rs`, et que l’autre tient dans son `provide.rs`.
#[test]
fn no_circle_between_domains() {
    let mut cited_by: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for (file, source) in business() {
        let from = place(file).0;
        cited_by.entry(from).or_default().extend(cited(source).filter(|(to, _)| *to != from && matches!(DOMAINS[*to].layer, Layer::Domain | Layer::Entry)).map(|(to, _)| to.to_string()));
    }
    let uses: Graph = DOMAINS.values().map(|domain| (domain.name.clone(), domain.uses.clone())).collect();
    for domain in DOMAINS.values().filter(|domain| domain.layer == Layer::Domain) {
        assert!(!reached(&uses, &domain.name).contains(domain.name.as_str()), "cercle dans `uses` : {} se sert de lui-même par les autres", domain.name);
        assert!(domain.uses.iter().all(|used| DOMAINS[used].layer == Layer::Domain), "`uses` de {} : un domaine métier seulement", domain.name);
    }
    let rising = cited_by.iter().flat_map(|(from, to)| to.iter().filter(|to| !DOMAINS[*from].uses.contains(*to)).map(move |to| format!("{from}/{to}")));
    none(rising, "lien à contresens (absent de `uses`) : déclarer le besoin dans son propre `api.rs`, l’autre domaine le tient dans son `provide.rs`");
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
    const CALLS: [&str; 6] = [".execute(", ".execute_batch(", ".query_row(", ".query_map(", ".prepare(", ".prepare_cached("];
    let texts: Vec<(&str, String)> = SOURCES.iter().filter(|(file, source)| file.contains('/') && CALLS.iter().any(|call| source.contains(call))).map(|(file, _)| (file.as_str(), queries(file))).collect();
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
