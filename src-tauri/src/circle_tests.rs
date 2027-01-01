//! Aucun fichier du cœur ne se cite en rond (`docs/domaines.md`, « Des étages dans un domaine »).
//!
//! Un nœud est un fichier hors essais et hors `adapters/`. Un lien est un nom d’un autre fichier dont il se sert, écrit
//! par `crate::`, `super::`, `self::`, un module enfant ou un `use`. Une reprise (`pub use`) n’est pas un lien : le nom
//! repris mène au fichier qui le définit.

use std::collections::{BTreeMap, BTreeSet};

use crate::layering::{adapter, SOURCES};

type Path = Vec<String>;

struct Import {
    path: Path,
    /// Le nom écrit dans le fichier ; `*` pour tout prendre.
    name: String,
    shared: bool,
}

#[derive(Default)]
struct Module {
    defined: BTreeSet<String>,
    imports: Vec<Import>,
    /// Les mots du fichier, sans ses `use`.
    words: BTreeSet<String>,
    /// Les chemins écrits hors des `use`, d’au moins deux noms.
    paths: Vec<Path>,
}

fn is_name(token: &str) -> bool {
    token.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
}

fn tokens(source: &str) -> Vec<&str> {
    let (mut found, mut at) = (Vec::new(), 0);
    while at < source.len() {
        let rest = &source[at..];
        let name = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(rest.len());
        let size = if name > 0 { name } else if rest.starts_with("::") { 2 } else { 1 };
        if !rest.starts_with(char::is_whitespace) {
            found.push(&rest[..size]);
        }
        at += size;
    }
    found
}

/// Les noms pris par un `use`, après ses premiers segments `before`. Rend la suite des jetons.
fn imported<'a>(mut rest: &'a [&'a str], before: &[String], shared: bool, found: &mut Vec<Import>) -> &'a [&'a str] {
    let mut path = before.to_vec();
    loop {
        match rest {
            ["::", after @ ..] => rest = after,
            ["{", after @ ..] => {
                rest = after;
                while !matches!(rest, [] | ["}", ..]) {
                    rest = imported(rest, &path, shared, found);
                    if let [",", after @ ..] = rest {
                        rest = after;
                    }
                }
                return rest.get(1..).unwrap_or_default();
            }
            ["*", after @ ..] => {
                found.push(Import { path, name: "*".into(), shared });
                return after;
            }
            [name, after @ ..] if is_name(name) => {
                if *name != "self" || path.is_empty() {
                    path.push(name.to_string());
                }
                if after.first() == Some(&"::") {
                    rest = after;
                    continue;
                }
                let (name, after) = match after {
                    ["as", alias, after @ ..] => (alias.to_string(), after),
                    _ => (path.last().cloned().unwrap_or_default(), after),
                };
                found.push(Import { path, name, shared });
                return after;
            }
            _ => return rest.get(1..).unwrap_or_default(),
        }
    }
}

/// Les jetons qui disent un lien : sans `pub(in …)`, qui est une visibilité, et sans les `super::` qui restent dans un
/// module écrit dans le même fichier.
fn linking(source: &str) -> Vec<&str> {
    let tokens = tokens(source);
    let (mut found, mut inner, mut depth, mut at) = (Vec::new(), Vec::new(), 0, 0);
    while at < tokens.len() {
        match tokens[at..] {
            ["pub", "(", "in", ..] => {
                found.push("pub");
                at += tokens[at..].iter().position(|token| *token == ")").unwrap_or(0);
            }
            ["super", ..] if !inner.is_empty() && found.last() != Some(&"::") => {
                let up = tokens[at..].chunks(2).take_while(|pair| *pair == ["super", "::"]).count();
                found.extend(["super", "::"].repeat(up.saturating_sub(inner.len())));
                if up <= inner.len() {
                    found.extend(["self", "::"]);
                }
                at += 2 * up;
                continue;
            }
            ["{", ..] => {
                depth += 1;
                if at > 1 && tokens[at - 2] == "mod" {
                    inner.push(depth);
                }
                found.push("{");
            }
            ["}", ..] => {
                if inner.last() == Some(&depth) {
                    inner.pop();
                }
                depth -= 1;
                found.push("}");
            }
            _ => found.push(tokens[at]),
        }
        at += 1;
    }
    found
}

fn read(source: &str) -> Module {
    const DEFINING: [&str; 9] = ["fn", "struct", "enum", "union", "trait", "type", "const", "static", "mod"];
    let tokens = linking(source);
    let (mut module, mut at) = (Module::default(), 0);
    while at < tokens.len() {
        let before = at.checked_sub(1).map(|at| tokens[at]);
        if tokens[at] == "use" && matches!(before, None | Some(";" | "{" | "}" | "]" | "pub" | ")")) {
            let rest = imported(&tokens[at + 1..], &[], matches!(before, Some("pub" | ")")), &mut module.imports);
            at = tokens.len() - rest.len();
            continue;
        }
        if !is_name(tokens[at]) {
            at += 1;
            continue;
        }
        if before.is_some_and(|word| DEFINING.contains(&word)) || (before == Some("mut") && at > 1 && tokens[at - 2] == "static") {
            module.defined.insert(tokens[at].into());
        }
        let mut path = vec![tokens[at].to_string()];
        while before != Some("::") && tokens.get(at + 1) == Some(&"::") && tokens.get(at + 2).is_some_and(|next| is_name(next)) {
            at += 2;
            path.push(tokens[at].into());
        }
        module.words.extend(path.iter().cloned());
        if path.len() > 1 {
            module.paths.push(path);
        }
        at += 1;
    }
    module
}

struct Code(BTreeMap<Path, Module>);

impl Code {
    fn of<'a>(files: impl Iterator<Item = (&'a str, &'a str)>) -> Self {
        Self(files.map(|(file, source)| {
            let file = file.trim_end_matches(".rs");
            (file.trim_end_matches("/mod").split('/').map(str::to_string).collect(), read(source))
        }).collect())
    }

    fn child(&self, module: &[String], name: &str) -> bool {
        self.0.contains_key(&[module, &[name.to_string()]].concat())
    }

    /// Un chemin écrit dans `module`, depuis la racine du cœur. Rien pour une bibliothèque.
    fn absolute(&self, module: &[String], path: &[String]) -> Option<Path> {
        match path.first()?.as_str() {
            "crate" => Some(path[1..].to_vec()),
            "self" => Some([module, &path[1..]].concat()),
            "super" => {
                let up = path.iter().take_while(|part| *part == "super").count();
                Some([&module[..module.len().checked_sub(up)?], &path[up..]].concat())
            }
            first if self.child(module, first) => Some([module, path].concat()),
            _ => None,
        }
    }

    fn named(&self, module: &[String], name: &str) -> Option<Path> {
        self.0[module].imports.iter().rev().filter(|import| import.name == name).find_map(|import| self.absolute(module, &import.path))
    }

    /// Le fichier qui définit ce que `path` désigne, à travers les reprises.
    fn holder(&self, path: &[String], seen: &mut BTreeSet<(Path, String)>) -> Option<Path> {
        if path.get(1).is_some_and(|part| part == "adapters") || !self.0.contains_key(path.get(..1)?) {
            return None;
        }
        let mut module = path[..1].to_vec();
        for (at, name) in path.iter().enumerate().skip(1) {
            if self.child(&module, name) {
                module.push(name.clone());
                continue;
            }
            if self.0[&module].defined.contains(name) || !seen.insert((module.clone(), name.clone())) {
                break;
            }
            if let Some(target) = self.named(&module, name) {
                return self.holder(&[&target, &path[at + 1..]].concat(), seen);
            }
            let taken = self.0[&module].imports.iter().filter(|import| import.name == "*").filter_map(|import| self.absolute(&module, &import.path));
            let held = taken.into_iter().find_map(|from| {
                self.holder(&[from, vec![name.clone()]].concat(), seen).filter(|held| self.0[held].defined.contains(name))
            });
            return Some(held.unwrap_or(module));
        }
        Some(module)
    }

    fn links(&self, module: &Path) -> BTreeSet<Path> {
        let code = &self.0[module];
        let mut used: Vec<Path> = Vec::new();
        for import in &code.imports {
            let Some(path) = self.absolute(module, &import.path) else { continue };
            if import.name != "*" {
                if code.words.contains(&import.name) || !(import.shared || self.child(module, &import.path[0])) {
                    used.push(path);
                }
            } else if let Some(from) = self.holder(&path, &mut BTreeSet::new()) {
                // Un import privé ne se voit que du fichier et de ses enfants.
                let within = module.starts_with(&from);
                let from = &self.0[&from];
                let offered = from.defined.iter().chain(from.imports.iter().filter(|import| import.shared || within).map(|import| &import.name));
                used.extend(offered.filter(|name| code.words.contains(*name) && !code.defined.contains(*name)).map(|name| [path.clone(), vec![name.clone()]].concat()));
            }
        }
        for path in &code.paths {
            used.extend(self.absolute(module, path).or_else(|| Some([self.named(module, &path[0])?, path[1..].to_vec()].concat())));
        }
        used.iter().filter_map(|path| self.holder(path, &mut BTreeSet::new())).filter(|held| held[0] == module[0] && held != module).collect()
    }

    /// Les groupes de fichiers qui se citent en rond.
    fn circles(&self) -> Vec<Vec<String>> {
        let links: BTreeMap<&Path, BTreeSet<Path>> = self.0.keys().map(|module| (module, self.links(module))).collect();
        let reach: BTreeMap<&Path, BTreeSet<&Path>> = links
            .keys()
            .map(|from| {
                let (mut seen, mut pending) = (BTreeSet::new(), vec![*from]);
                while let Some(module) = pending.pop() {
                    pending.extend(links[module].iter().filter(|next| seen.insert(*next)));
                }
                (*from, seen)
            })
            .collect();
        let circle = |module: &Path| reach[module].iter().filter(|other| reach[**other].contains(module)).map(|other| other.join("/")).collect::<Vec<_>>();
        let found: BTreeSet<Vec<String>> = links.keys().map(|module| circle(module)).filter(|circle| !circle.is_empty()).collect();
        found.into_iter().collect()
    }
}

#[test]
fn no_file_is_cited_in_a_circle() {
    let code = Code::of(SOURCES.iter().filter(|(file, _)| file.contains('/') && !adapter(file)).map(|(file, source)| (file.as_str(), source.as_str())));
    let links: usize = code.0.keys().map(|module| code.links(module).len()).sum();
    assert!(links > 1000, "les liens ne sont plus trouvés : {links}");
    let circles = code.circles();
    assert!(
        circles.is_empty(),
        "fichiers qui se citent en rond : descendre ce qui est partagé, ou rendre un résultat que l’appelant applique (`docs/domaines.md`) :\n{circles:#?}"
    );
}

/// Chaque façon d’écrire un lien est vue, et une reprise n’en est pas un.
#[test]
fn a_circle_is_seen_however_it_is_written() {
    let circles = |files: &[(&str, &str)]| Code::of(files.iter().copied()).circles();
    let pair = vec![vec!["pill/a".to_string(), "pill/b".to_string()]];
    let root = ("pill/mod.rs", "mod a; mod b; pub(crate) use b::{Shown as Seen, *};");
    for back in ["use super::a::run;", "use crate::{kernel::now, pill::{a::{self, run}}};", "fn f() { super::a::run() }", "use super::a; fn f() { a::run() }", "use super::*; fn f() { a::run() }"] {
        assert_eq!(circles(&[root, ("pill/a.rs", "use super::b::Shown; pub fn run() {}"), ("pill/b.rs", &format!("pub struct Shown; {back}"))]), pair, "{back}");
    }
    for through_the_root in ["use super::Seen;", "use super::Shown;", "fn f(seen: crate::pill::Seen) {}"] {
        assert_eq!(circles(&[root, ("pill/a.rs", through_the_root), ("pill/b.rs", "pub struct Shown; use super::a;")]), pair, "{through_the_root}");
    }
    let straight = [root, ("pill/a.rs", "use super::Shown; pub fn run() {}"), ("pill/b.rs", "pub struct Shown;")];
    assert!(circles(&straight).is_empty(), "une reprise n’est pas un lien");
    for inside in ["pub(in crate::pill::a) struct Shown;", "pub struct Shown; mod made { use super::Shown; fn f(a: super::super::b::Shown) {} }"] {
        assert!(circles(&[root, ("pill/a.rs", "use super::b::Shown;"), ("pill/b.rs", inside)]).is_empty(), "{inside}");
    }
    let inline = [root, ("pill/a.rs", "use super::b::Shown;"), ("pill/b.rs", "pub struct Shown; mod made { use super::super::a; }")];
    assert_eq!(circles(&inline), pair, "un module écrit dans le fichier cite encore ses voisins");
    let parent = [("pill/mod.rs", "mod a; pub struct Pill; fn f() { a::run() }"), ("pill/a.rs", "use super::Pill; pub fn run(pill: Pill) {}")];
    assert_eq!(circles(&parent), vec![vec!["pill".to_string(), "pill/a".to_string()]], "un parent et son enfant comptent aussi");
    let taken = [("pill/mod.rs", "mod a; pub use a::*; pub struct Pill; fn f() { run() }"), ("pill/a.rs", "use std::sync::Arc; use super::Pill; pub fn run(pill: Pill) {}")];
    assert_eq!(circles(&taken), vec![vec!["pill".to_string(), "pill/a".to_string()]], "un parent qui se sert de ce qu’il reprend de son enfant");
    let apart = [("pill/mod.rs", "mod a; pub use a::*; use std::sync::Arc; pub struct Pill(Arc<u8>);"), taken[1]];
    assert!(circles(&apart).is_empty(), "un import privé de l’enfant n’est pas repris");
}
