//! Cliquet du chargement (CLAUDE.md, « UI d’abord, asynchrone par défaut »). Relit les sources et refuse :
//! - une commande `#[tauri::command]` synchrone : elle s’exécute sur le fil principal et fige toutes les fenêtres ;
//! - le protocole `alfred-page` synchrone, pour la même raison ;
//! - une commande ou une route locale qui ne passe plus par `blocking::off_workers` ;
//! - un appel bloquant (disque, git, processus, SQLite, sommeil) de plus dans un chemin asynchrone, et une tâche lancée
//!   sans `blocking::spawn` de plus : le nombre actuel de chaque domaine est figé (`loading_ratchet.baseline.json`, par
//!   fichier).
//!
//! Le total d’un domaine ne monte jamais. Quand il baisse, ou qu’un appel change de fichier dans son domaine (il part dans
//! `adapters/`) : `ALFRED_BASELINE=write cargo test --lib loading_ratchet` met le relevé à jour (il ne sait que baisser).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

type Counts = BTreeMap<String, usize>;

/// Commandes qui restent sur le fil principal : elles n’ont aucun travail à faire (`verify_result` : banc de
/// vérification, absent des versions normales).
const MAIN_THREAD: [&str; 3] = ["alfred_open_devtools", "alfred_restart", "verify_result"];

/// Appels bloquants cherchés. Un verrou court en mémoire n’en fait pas partie.
const BLOCKING: [&str; 19] = [
    "fs::",
    // Disque « au mieux » (`best_effort.rs`) : bloquant aussi. `missing_ok` enveloppe un `fs::` déjà compté, et
    // `remove_file_async` ne bloque pas.
    "best_effort::remove_file(",
    "best_effort::remove_dir_all(",
    "best_effort::remove_empty_dir(",
    "best_effort::write(",
    "best_effort::create_dir_all(",
    "best_effort::read_if_exists(",
    "Command::new(",
    ".output()",
    "thread::sleep(",
    "block_on(",
    "git::",
    "space_db::open(",
    ".open_database(",
    "Connection::open(",
    "lock_db(",
    "app_db.lock(",
    "app_db()",
    "transpile::",
];
/// Ce qui porte déjà le travail hors des fils d’exécution.
const MOVED: [&str; 4] = ["spawn_blocking(", "blocking(", "blocking::run(", "thread::spawn("];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn sources() -> Vec<(String, String)> {
    let mut pending = vec![root()];
    let mut found = Vec::new();
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if path.is_dir() {
                // `tests/` : des essais, comme `x_tests.rs`.
                if name != "tests" {
                    pending.push(path);
                }
            } else if name.ends_with(".rs") && !name.contains("tests") && name != "generated.rs" && name != "loading_ratchet.rs" {
                let relative = path.strip_prefix(root()).unwrap().to_string_lossy().replace('\\', "/");
                found.push((relative, code(&std::fs::read_to_string(&path).unwrap())));
            }
        }
    }
    found.sort();
    found
}

/// Le code seul, en ASCII : commentaires et chaînes effacés, modules de test retirés.
pub(crate) fn code(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len());
    let mut at = 0;
    let starts = |at: usize, text: &str| text.chars().enumerate().all(|(offset, c)| chars.get(at + offset) == Some(&c));
    while at < chars.len() {
        if starts(at, "//") {
            while at < chars.len() && chars[at] != '\n' {
                at += 1;
            }
        } else if starts(at, "/*") {
            while at < chars.len() && !starts(at, "*/") {
                at += 1;
            }
            at += 2;
        } else if chars[at] == 'r' && (starts(at, "r\"") || starts(at, "r#")) && !chars.get(at.wrapping_sub(1)).is_some_and(|c| c.is_alphanumeric() || *c == '_') {
            let hashes = chars[at + 1..].iter().take_while(|c| **c == '#').count();
            if chars.get(at + 1 + hashes) != Some(&'"') {
                out.push(chars[at]);
                at += 1;
                continue;
            }
            let end = format!("\"{}", "#".repeat(hashes));
            at += 2 + hashes;
            while at < chars.len() && !starts(at, &end) {
                at += 1;
            }
            at += end.len();
            out.push_str("\"\"");
        } else if chars[at] == '"' {
            at += 1;
            while at < chars.len() && chars[at] != '"' {
                at += if chars[at] == '\\' { 2 } else { 1 };
            }
            at += 1;
            out.push_str("\"\"");
        } else if chars[at] == '\'' && (chars.get(at + 2) == Some(&'\'') || chars.get(at + 1) == Some(&'\\')) {
            at += if chars[at + 1] == '\\' { 3 } else { 2 };
            while at < chars.len() && chars[at] != '\'' {
                at += 1;
            }
            at += 1;
            out.push(' ');
        } else {
            out.push(if chars[at].is_ascii() { chars[at] } else { '?' });
            at += 1;
        }
    }
    // Modules et fonctions de test : de l’attribut à l’accolade fermante (ou au point-virgule).
    while let Some(start) = out.find("#[cfg(test)]") {
        let body = out[start..].find(['{', ';']).map_or(out.len(), |offset| start + offset);
        let end = if out[body..].starts_with('{') { closing(&out, body, '{', '}') } else { body };
        out.replace_range(start..(end + 1).min(out.len()), "");
    }
    out
}

/// Position du délimiteur qui ferme celui de `open`.
fn closing(text: &str, open: usize, left: char, right: char) -> usize {
    let mut depth = 0;
    for (offset, c) in text[open..].char_indices() {
        if c == left {
            depth += 1;
        } else if c == right {
            depth -= 1;
            if depth == 0 {
                return open + offset;
            }
        }
    }
    text.len().saturating_sub(1)
}

fn positions<'a>(text: &'a str, pattern: &'a str) -> impl Iterator<Item = usize> + 'a {
    text.match_indices(pattern).map(|(at, _)| at)
}

fn word_before(text: &str, at: usize) -> bool {
    text[..at].chars().next_back().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Appels bloquants dans les corps `async` d’un fichier, hors de ce qui est déjà porté ailleurs.
fn blocking_calls(text: &str) -> usize {
    let mut asynchronous = vec![false; text.len()];
    for start in positions(text, "async ").filter(|at| !word_before(text, *at)) {
        let rest = &text[start + 6..];
        let body = if rest.starts_with("fn ") || rest.starts_with("move {") || rest.starts_with('{') || rest.starts_with("move |") {
            rest.find('{').map(|offset| start + 6 + offset)
        } else {
            None
        };
        if let Some(body) = body {
            asynchronous[body..=closing(text, body, '{', '}')].fill(true);
        }
    }
    for moved in MOVED {
        for start in positions(text, moved).filter(|at| !word_before(text, *at)) {
            let open = start + moved.len() - 1;
            asynchronous[open..=closing(text, open, '(', ')')].fill(false);
        }
    }
    BLOCKING
        .iter()
        .flat_map(|pattern| positions(text, pattern).map(move |at| (pattern, at)))
        .filter(|(pattern, at)| {
            let named = pattern.starts_with(char::is_alphabetic) && word_before(text, *at);
            asynchronous[*at] && !named && !text[..*at].ends_with("tokio::")
        })
        .count()
}

/// Tâches lancées sans céder les fils d’exécution : par une fonction, ou par une méthode (`handle.spawn(…)`,
/// `runtime.spawn(…)`, `JoinSet`). Un processus (`.spawn()`) et un fil (`.spawn(move || …)`) ne sont pas des tâches.
fn bare_spawns(text: &str) -> usize {
    ["tokio::spawn(", "tokio::task::spawn(", "async_runtime::spawn(", "app_runtime::spawn(", ".spawn("]
        .iter()
        .flat_map(|pattern| positions(text, pattern).map(move |at| (pattern, text[at + pattern.len()..].trim_start())))
        .filter(|(pattern, inside)| {
            let thread = inside.trim_start_matches("move").trim_start().starts_with('|');
            let task = !pattern.starts_with('.') || !(inside.starts_with(')') || thread);
            let moved = ["off_workers(", "blocking::off_workers(", "crate::kernel::blocking::off_workers("];
            task && !moved.iter().any(|moved| inside.starts_with(moved))
        })
        .count()
}

fn synchronous_commands(text: &str) -> Vec<String> {
    positions(text, "#[tauri::command")
        .filter_map(|at| {
            let declaration = &text[at..at + text[at..].find('{')?];
            let function = declaration.find("fn ")?;
            let name = declaration[function + 3..].split('(').next()?.trim().to_string();
            (!declaration[..function].contains("async ")).then_some(name)
        })
        .collect()
}

/// Les domaines dont le total monte.
fn raised_domains(now: &Counts, before: &Counts) -> Vec<String> {
    let total = |counts: &Counts| {
        let mut sums = Counts::new();
        for (file, count) in counts {
            *sums.entry(file.split('/').next().unwrap_or_default().to_string()).or_default() += count;
        }
        sums
    };
    let frozen = total(before);
    total(now)
        .into_iter()
        .filter_map(|(domain, count)| {
            let kept = frozen.get(&domain).copied().unwrap_or(0);
            (count > kept).then(|| format!("{domain} {kept} → {count}"))
        })
        .collect()
}

#[test]
fn a_call_may_change_file_but_never_be_added() {
    let counts = |files: &[(&str, usize)]| files.iter().map(|(file, count)| (file.to_string(), *count)).collect::<Counts>();
    let before = counts(&[("voice/mod.rs", 2), ("ai/mod.rs", 1)]);
    assert!(raised_domains(&counts(&[("voice/adapters/say.rs", 2), ("ai/mod.rs", 1)]), &before).is_empty());
    assert_eq!(raised_domains(&counts(&[("voice/mod.rs", 2), ("voice/adapters/say.rs", 1)]), &before), ["voice 2 → 3"]);
    // D’un domaine à l’autre, c’est un ajout.
    assert_eq!(raised_domains(&counts(&[("voice/mod.rs", 1), ("ai/mod.rs", 2)]), &before), ["ai 1 → 2"]);
}

#[test]
fn nothing_blocks_the_main_thread_and_blocking_calls_never_increase() {
    let sources = sources();
    assert!(sources.len() > 80, "les sources sont bien lues ({})", sources.len());
    let all = |name: &str| sources.iter().find(|(file, _)| file == name).map(|(_, text)| text.as_str()).unwrap();

    let synchronous: Vec<String> = sources.iter().flat_map(|(_, text)| synchronous_commands(text)).collect();
    let forbidden: Vec<&String> = synchronous.iter().filter(|name| !MAIN_THREAD.contains(&name.as_str())).collect();
    assert!(forbidden.is_empty(), "commande Tauri synchrone, donc sur le fil principal : {forbidden:?}. La déclarer `async`.");

    // Le point d’entrée des pages, des commandes et des routes locales.
    assert!(!all("lib.rs").contains("register_uri_scheme_protocol("), "protocole synchrone : il fige la fenêtre");
    assert!(all("lib.rs").contains("register_asynchronous_uri_scheme_protocol("));
    assert!(all("entry/dispatch.rs").contains("blocking::off_workers(Box::pin(route("), "`dispatch` cède les fils d’exécution");
    assert!(all("entry/server.rs").contains("from_fn(off_workers)"), "les routes locales cèdent les fils d’exécution");

    let space = sources.iter().filter(|(file, _)| file.starts_with("space/"));
    assert!(space.clone().count() > 0 && !space.into_iter().any(|(_, text)| text.contains("transpile_in(")), "la relecture de l’espace recompile toutes ses pages");

    let count = |rule: fn(&str) -> usize| -> Counts {
        sources.iter().map(|(file, text)| (file.clone(), rule(text))).filter(|(_, count)| *count > 0).collect()
    };
    let current = BTreeMap::from([("blocking".to_string(), count(blocking_calls)), ("spawn".to_string(), count(bare_spawns))]);
    let file = root().join("loading_ratchet.baseline.json");
    let baseline: BTreeMap<String, Counts> =
        std::fs::read_to_string(&file).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
    let mut raised = Vec::new();
    let mut changed = Vec::new();
    for (rule, counts) in &current {
        let frozen = baseline.get(rule).cloned().unwrap_or_default();
        raised.extend(raised_domains(counts, &frozen).into_iter().map(|line| format!("{rule} : {line}")));
        for name in counts.keys().chain(frozen.keys()).collect::<std::collections::BTreeSet<_>>() {
            let (now, before) = (counts.get(name).copied().unwrap_or(0), frozen.get(name).copied().unwrap_or(0));
            if now != before {
                changed.push(format!("{rule} : {name} {before} → {now}"));
            }
        }
    }
    let write = std::env::var("ALFRED_BASELINE").is_ok_and(|mode| mode == "write");
    if write && (raised.is_empty() || !file.exists()) {
        std::fs::write(&file, serde_json::to_string_pretty(&current).unwrap() + "\n").unwrap();
        return;
    }
    assert!(
        raised.is_empty(),
        "travail bloquant ajouté dans un chemin asynchrone :\n{}\nFichiers :\n{}\nLe mettre dans `spawn_blocking` ou `blocking::run` ; lancer une tâche de fond par `blocking::spawn`. Ne jamais relever le compte.",
        raised.join("\n"),
        changed.join("\n")
    );
    assert!(changed.is_empty(), "compte en baisse ou déplacé, à mettre à jour (ALFRED_BASELINE=write) :\n{}", changed.join("\n"));
}

/// Le relevé voit ce qu’il doit voir, et seulement cela.
#[test]
fn the_reading_of_the_sources_is_exact() {
    let text = code(
        "async fn a() { std::fs::read(\"x\"); tokio::fs::read(1); spawn_blocking(move || { std::fs::read(2) }); }\n\
         fn b() { std::fs::read(3); let f = async move { Command::new(\"git\").output() }; }\n\
         // async fn c() { std::fs::read(4); }\nconst D: &str = \"async fn d() { std::fs::read(5) }\";\n\
         #[cfg(test)]\nmod tests { async fn e() { std::fs::read(6); } }\n\
         async fn f() { tokio::spawn(async {}); tokio::spawn(blocking::off_workers(g())); }",
    );
    assert_eq!(blocking_calls(&text), 3, "{text}");
    assert_eq!(bare_spawns(&text), 1);
    let methods = code(
        "fn a() { handle.spawn(async {}); runtime\n.spawn(\nwork); set.spawn(async move {}); }\n\
         fn b() { handle.spawn(off_workers(work)); set.spawn(crate::kernel::blocking::off_workers(async {})); }\n\
         fn c() { command.spawn(); scope.spawn(|| 1); builder.spawn(move || 2); scope.spawn(move |_| 3); }",
    );
    assert_eq!(bare_spawns(&methods), 3, "{methods}");
    let commands = code("#[tauri::command]\npub fn lent() {}\n#[tauri::command]\npub async fn vif() {}\n#[tauri::command(rename_all = \"x\")]\nfn autre(a: u8) {}");
    assert_eq!(synchronous_commands(&commands), ["lent", "autre"]);
}
