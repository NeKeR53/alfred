use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::*;
use crate::accounts::clients::testing::test_state;

/// Fichiers dont les littéraux à points ne sont pas des commandes (git, processus, événements d’un harnais).
const NOT_DISPATCHERS: [&str; 4] = ["platform/git.rs", "accounts/folder_git.rs", "pill/adapters/bar_windows.rs", "agents/opencode/"];

fn files(dir: &Path, extensions: &[&str], found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files(&path, extensions, found);
        } else if path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| extensions.contains(&ext)) {
            found.push(path);
        }
    }
}

/// Littéraux `"a.b"` d’un texte, avec ce qui précède et ce qui suit.
fn literals(text: &str) -> Vec<(&str, &str, &str)> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(start) = text[from..].find('"').map(|at| from + at) {
        let Some(end) = text[start + 1..].find('"').map(|at| start + 1 + at) else { break };
        let word = &text[start + 1..end];
        let dotted = word.contains('.')
            && word.starts_with(|c: char| c.is_ascii_lowercase())
            && !word.ends_with('.')
            && word.chars().all(|c| c.is_ascii_alphanumeric() || c == '.');
        if dotted {
            found.push((&text[..start], word, &text[end + 1..]));
            from = end + 1;
        } else {
            from = start + 1;
        }
    }
    found
}

/// Tout ce que `dispatch` connaît : les bras de `match` et les comparaisons de `command`.
fn known_by_dispatch() -> BTreeMap<String, String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut sources = Vec::new();
    files(&root, &["rs"], &mut sources);
    let mut known = BTreeMap::new();
    for path in sources {
        let name = path.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        let leaf = name.rsplit('/').next().unwrap();
        // `function_tests.rs` est le service des tests de fonctions, pas un fichier d’essais.
        let trial = (leaf.ends_with("tests.rs") && leaf != "function_tests.rs") || leaf.starts_with("tests_");
        if trial || name.starts_with("entry/agent_app") || NOT_DISPATCHERS.iter().any(|skip| name.starts_with(skip)) {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        // Le module d’essais écrit à la fin du fichier ; une déclaration `mod tests;` ne coupe rien.
        let text = text.split("\n#[cfg(test)]\nmod tests {").next().unwrap();
        let code: String = text.lines().filter(|line| !line.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
        for (before, word, after) in literals(&code) {
            let (before, after) = (before.trim_end(), after.trim_start());
            let arm = after.starts_with("=>")
                || (after.starts_with('|') && !after.starts_with("||"))
                || (before.ends_with('|') && !before.ends_with("||"))
                || after.starts_with("if ") && after.lines().next().is_some_and(|line| line.contains("=>"))
                || ["command ==", "command !=", "command.as_str() =="].iter().any(|test| before.ends_with(test));
            if arm {
                if name != "voice/library.rs" {
                    known.insert(word.to_string(), name.clone());
                }
            }
        }
        // La bibliothèque de voix reçoit la fin du nom : ses bras n’ont pas toujours de point.
        if name == "voice/library.rs" {
            let handler = code.split("pub(super) async fn handle(").nth(1).expect("le gestionnaire des voix");
            for line in handler.split("\n}").next().unwrap().lines() {
                if let Some((word, _)) = line.trim().strip_prefix('"').and_then(|rest| rest.split_once("\" =>")) {
                    known.insert(format!("voice.library.{word}"), name.clone());
                }
            }
        }
    }
    known
}

/// Commandes que la fenêtre appelle : le premier argument d’un `invoke`.
fn called_by_front() -> BTreeMap<String, String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../src");
    let mut sources = Vec::new();
    files(&root, &["ts", "tsx"], &mut sources);
    let mut called = BTreeMap::new();
    for path in sources {
        let name = path.to_string_lossy().to_string();
        if name.contains(".test.") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        for (before, word, _) in literals(&text) {
            let Some(before) = before.trim_end().strip_suffix('(') else { continue };
            // `invoke("x")` ou `invoke<Type>("x")`.
            let generic = before.ends_with('>') && before.rfind("invoke<").is_some_and(|at| before.len() - at < 160);
            if before.ends_with("invoke") || generic {
                called.insert(word.to_string(), name.clone());
            }
        }
    }
    called
}

fn excluded(command: &str) -> bool {
    EXCLUDED.iter().any(|(pattern, _)| match pattern.strip_suffix('*') {
        Some(prefix) => command.starts_with(prefix),
        None => *pattern == command,
    })
}

fn carried(command: &str) -> bool {
    CARRIED.iter().any(|(known, _)| *known == command)
}

#[test]
fn every_command_is_accounted_for() {
    let dispatch = known_by_dispatch();
    let front = called_by_front();
    assert!(dispatch.len() > 400 && front.len() > 200, "lecture des sources : {} et {}", dispatch.len(), front.len());
    let missing: Vec<String> = dispatch
        .iter()
        .chain(front.iter())
        .filter(|(command, _)| find(command).is_none() && !carried(command) && !excluded(command))
        .map(|(command, file)| format!("{command} ({file})"))
        .collect();
    assert!(
        missing.is_empty(),
        "Commandes sans sort pour les agents (agent_app.rs : FAMILIES, CARRIED ou EXCLUDED avec sa raison) :\n{}",
        missing.join("\n")
    );
}

#[test]
fn the_table_only_names_real_commands_and_real_tools() {
    // Quelques gestionnaires listent leurs noms au lieu d’un bras : la fenêtre les prouve.
    let mut dispatch = known_by_dispatch();
    dispatch.extend(called_by_front());
    let (state, _data) = test_state();
    let mut seen = std::collections::BTreeSet::new();
    for (family, _, entries) in FAMILIES {
        for entry in entries.iter() {
            assert!(dispatch.contains_key(entry.command), "{family} : « {} » n’existe pas dans dispatch", entry.command);
            assert!(seen.insert(entry.command), "deux fois : {}", entry.command);
            assert!(!carried(entry.command), "à la fois dans la table et portée : {}", entry.command);
            assert!(!EXCLUDED.iter().any(|(pattern, _)| *pattern == entry.command), "à la fois dans la table et écartée : {}", entry.command);
        }
    }
    // Les commandes de secrets ne sont jamais offertes.
    for secret in ["secrets.reveal", "secrets.writeEnvFile", "webhooks.secret", "webhooks.rotate", "automations.secret", "automations.rotate", "vault.save", "skillsApm.setToken"] {
        assert!(find(secret).is_none(), "{secret}");
    }
    let mut tools: Vec<String> = crate::entry::agent_tools::tools(&state, "c1").iter().filter_map(|tool| tool["name"].as_str().map(str::to_string)).collect();
    // `screen` : l’outil des gestes de la pastille (AP-171), écrit par son lot.
    tools.extend(["run".to_string(), "say".to_string(), "screen".to_string()]);
    for (command, tool) in CARRIED {
        assert!(dispatch.contains_key(*command), "portée mais inconnue : {command}");
        assert!(tools.iter().any(|known| known == tool), "{command} : l’outil « {tool} » n’existe pas");
    }
    for (pattern, reason) in EXCLUDED {
        assert!(!reason.is_empty());
        let matches = match pattern.strip_suffix('*') {
            Some(prefix) => dispatch.keys().any(|command| command.starts_with(prefix)),
            None => dispatch.contains_key(*pattern),
        };
        assert!(matches, "écartée mais inconnue : {pattern}");
    }
}

#[test]
fn an_answer_never_carries_a_secret_value() {
    let mut value = json!({
        "secret": "abc", "hasSecret": true, "clients": [{ "token": "t0k", "url": "https://moi:t0k@exemple.test/x", "key": "notes/api" }],
        "mail": "a@exemple.test", "site": "https://exemple.test/@nom",
    });
    redact(&mut value);
    let text = value.to_string();
    assert!(!text.contains("abc") && !text.contains("t0k"), "{text}");
    assert_eq!(value["hasSecret"], json!(true));
    assert_eq!(value["clients"][0]["key"], json!("notes/api"));
    assert_eq!(value["site"], json!("https://exemple.test/@nom"));
    assert_eq!(value["mail"], json!("a@exemple.test"));
}

async fn app(state: &Shared, args: Value) -> AppResult<Value> {
    crate::entry::agent_tools::run_tool(state, "c1", TOOL, &args).await
}

#[test]
fn what_only_one_system_has_is_said_clearly() {
    for only in ONLY {
        let entry = find(only.command).expect(only.command);
        if let Some(name) = only.argument {
            assert!(entry.args.split_whitespace().any(|spec| spec.starts_with(name)), "{name}");
        }
    }
    for os in ["macos", "windows"] {
        assert_eq!(missing_on(os, "background.set", &json!({ "keepOnClose": true })), None);
        assert_eq!(missing_on(os, "settings.set", &json!({ "key": "home" })), None);
    }
    assert_eq!(missing_on("windows", "background.set", &json!({ "home": "bar" })), None);
    assert_eq!(missing_on("windows", "cli.installScoop", &json!({})), None);
    assert!(missing_on("macos", "background.set", &json!({ "home": "bar" })).unwrap().contains("Windows"));
    assert!(missing_on("macos", "cli.installScoop", &json!({})).unwrap().contains("cli.choose"));
    let modules = help(Some("modules")).unwrap();
    let scoop = modules["commands"].as_array().unwrap().iter().find(|c| c["command"] == "cli.installScoop").unwrap();
    assert_eq!(scoop["system"], json!("Windows seulement"));
}

#[tokio::test]
async fn help_comes_on_demand() {
    let (state, _data) = test_state();
    let families = app(&state, json!({})).await.unwrap();
    assert_eq!(families["families"].as_array().unwrap().len(), FAMILIES.len());
    let automations = app(&state, json!({ "family": "automations" })).await.unwrap();
    let first = &automations["commands"][0];
    assert_eq!((first["command"].as_str(), first["effect"].as_str()), (Some("automations.setEnabled"), Some("change")));
    assert_eq!(first["args"][0], json!({ "name": "id", "type": "string", "required": true }));
    assert!(app(&state, json!({ "family": "rien" })).await.unwrap_err().message.contains("automations"));
    let carried = app(&state, json!({ "command": "meetings.list" })).await.unwrap_err();
    assert!(carried.message.contains("`meetings`"), "{}", carried.message);
}

#[tokio::test]
async fn a_setting_is_changed_journalled_and_announced() {
    let (state, _data) = test_state();
    let mut events = state.events.subscribe();
    let answer = app(&state, json!({ "command": "settings.set", "args": { "key": "appearance.locale", "value": "en" } })).await.unwrap();
    assert_eq!(answer["effect"], json!("change"));
    let read = app(&state, json!({ "command": "settings.get", "args": { "key": "appearance.locale" } })).await.unwrap();
    assert_eq!(read["result"], json!("en"));
    let mut announced = false;
    while let Ok(event) = events.try_recv() {
        announced |= event.name == "settings:changed";
    }
    assert!(announced);
    let journal = app(&state, json!({ "command": "journal.recentRuns", "args": {} })).await;
    assert!(journal.is_ok());
    crate::kernel::i18n::apply_setting(None);
}

#[tokio::test]
async fn navigation_sends_the_window_to_the_right_place() {
    let (state, _data) = test_state();
    let mut events = state.events.subscribe();
    app(&state, json!({ "command": "app.open", "args": { "settings": "voix" } })).await.unwrap();
    let opened = loop {
        let event = events.try_recv().expect("l’événement d’ouverture");
        if event.name == crate::pill::OPEN_EVENT {
            break event;
        }
    };
    assert_eq!(opened.payload, json!({ "settings": "voix" }));
}

#[tokio::test]
async fn a_conversation_is_changed_by_the_window_and_its_deletion_says_what_goes() {
    let (state, _data) = test_state();
    crate::entry::dispatch::dispatch(state.clone(), "conversations.save", json!({ "conversation": { "id": "vieille", "title": "Devis", "createdAt": 1, "updatedAt": 2, "turns": [] } }))
        .await
        .unwrap();
    let mut events = state.events.subscribe();
    let window = state.clone();
    tokio::spawn(async move {
        loop {
            let event = events.recv().await.unwrap();
            if event.name == "app:conversation" {
                assert_eq!(event.payload["action"], json!("delete"));
                window.resolve_ui(event.payload["requestId"].as_str().unwrap(), Ok(json!({ "done": true }))).unwrap();
            }
        }
    });
    let answer = app(&state, json!({ "command": "conversations.delete", "args": { "id": "vieille" } })).await.unwrap();
    assert_eq!(answer["effect"], json!("irreversible"));
    assert_eq!(answer["deleted"]["title"], json!("Devis"), "{answer}");
}

/// Mesures demandées : le temps de dix commandes, et le poids ajouté au contexte d’un agent.
/// `cargo test --lib agent_app::tests::measures -- --ignored --nocapture`
#[tokio::test]
#[ignore = "mesure"]
async fn measures() {
    let (state, _data) = test_state();
    let commands = [
        ("conversations.list", json!({})),
        ("schedules.list", json!({})),
        ("pill.activities.state", json!({})),
        ("meetings.settings.get", json!({})),
        ("settings.get", json!({ "key": "appearance.locale" })),
        ("backups.list", json!({})),
        ("marketplace.list", json!({})),
        ("settings.set", json!({ "key": "appearance.textScale", "value": 1 })),
        ("pill.live.setSettings", json!({ "bargeIn": true })),
        ("backups.create", json!({})),
    ];
    for (command, args) in commands {
        let started = Instant::now();
        let outcome = app(&state, json!({ "command": command, "args": args })).await;
        let took: Duration = started.elapsed();
        println!("MESURE {command} : {:.1} ms{}", took.as_secs_f64() * 1000.0, outcome.err().map(|error| format!(" (erreur : {})", error.message)).unwrap_or_default());
    }
    println!("MESURE définition de l’outil : {} caractères", tool().to_string().chars().count());
    println!("MESURE aide des familles : {} caractères", help(None).unwrap().to_string().chars().count());
    for (family, ..) in FAMILIES {
        println!("MESURE famille {family} : {} caractères", help(Some(family)).unwrap().to_string().chars().count());
    }
    println!("MESURE commandes : {} ; portées : {} ; écartées : {}", all_entries().count(), CARRIED.len(), EXCLUDED.len());
}
