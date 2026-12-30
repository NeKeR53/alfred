//! `codex app-server` partagé : le vrai `codex` du poste, dans un `CODEX_HOME` à lui, avec un faux modèle scripté
//! (API Responses, aucun compte, aucun réseau). Ignoré par défaut, comme `tests_reel` :
//! `cargo test --lib agents::tests_codex -- --ignored --nocapture`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::response::IntoResponse;
use futures_util::StreamExt;
use serde_json::{json, Value};

use super::session;
use super::Output;
use crate::kernel::state::{AppState, ServerInfo};

static CALLS: AtomicUsize = AtomicUsize::new(0);
/// Requêtes reçues par le faux modèle.
pub(super) static ASKED: std::sync::Mutex<Vec<Value>> = std::sync::Mutex::new(Vec::new());

/// Arrête les serveurs de l’essai, même s’il échoue.
pub(super) struct Servers;

impl Drop for Servers {
    fn drop(&mut self) {
        super::shutdown();
    }
}

fn event(kind: &str, mut body: Value) -> String {
    body["type"] = json!(kind);
    format!("event: {kind}\ndata: {body}\n\n")
}

fn completed(id: usize) -> String {
    let usage = json!({ "input_tokens": 1, "input_tokens_details": null, "output_tokens": 1, "output_tokens_details": null, "total_tokens": 2 });
    event("response.completed", json!({ "response": { "id": format!("resp_{id}"), "usage": usage } }))
}

/// Texte de l’entrée, sans les consignes : messages de l’utilisateur et résultats d’outils.
fn last_input(body: &Value) -> Value {
    body["input"].as_array().and_then(|input| input.last()).cloned().unwrap_or_default()
}

/// Arguments de `wait_agent`, d’après le schéma que Codex donne au modèle : sa liste, sinon `id`.
fn wait_arguments(tools: &Value, id: &str) -> Value {
    fn find(value: &Value) -> Option<&Value> {
        match value {
            Value::Object(map) if map.get("name").and_then(Value::as_str) == Some("wait_agent") => Some(value),
            Value::Object(map) => map.values().find_map(find),
            Value::Array(items) => items.iter().find_map(find),
            _ => None,
        }
    }
    let list = find(tools).and_then(|tool| tool["parameters"]["properties"].as_object()?.iter().find(|(_, schema)| schema["type"] == "array"));
    match list {
        Some((name, _)) => Value::Object([(name.clone(), json!([id]))].into_iter().collect()),
        None => json!({ "id": id }),
    }
}

/// Réponse du faux modèle : le mot clé du dernier message choisit l’outil.
async fn responses(axum::Json(body): axum::Json<Value>) -> impl IntoResponse {
    let call = CALLS.fetch_add(1, Ordering::SeqCst);
    if let Ok(mut asked) = ASKED.lock() {
        asked.push(body.clone());
    }
    let last = last_input(&body);
    let asked = last["role"] == "user";
    let text = last.to_string();
    let tools: Vec<String> =
        body["tools"].as_array().into_iter().flatten().filter_map(|tool| tool["name"].as_str().map(str::to_owned)).collect();
    let shell = |command: &str| {
        let (name, arguments) = if tools.iter().any(|tool| tool == "shell_command") {
            ("shell_command", json!({ "command": command }))
        } else if tools.iter().any(|tool| tool == "exec_command") {
            ("exec_command", json!({ "cmd": command }))
        } else {
            ("shell", json!({ "command": ["bash", "-lc", command] }))
        };
        let item = json!({ "type": "function_call", "name": name, "arguments": arguments.to_string(), "call_id": format!("call_{call}") });
        vec![event("response.output_item.done", json!({ "item": item })), completed(call)]
    };
    let message = |id: String, text: String| {
        let item = json!({ "type": "message", "role": "assistant", "id": id, "content": [{ "type": "output_text", "text": text }] });
        event("response.output_item.done", json!({ "item": item }))
    };
    let created = event("response.created", json!({ "response": { "id": format!("resp_{call}") } }));
    // `APPEL {"tool": …, "input": …}` : l’outil et ses arguments, tels quels ; `COMMANDE …` : une commande.
    let said = last["content"].as_array().and_then(|content| content.last()).and_then(|part| part["text"].as_str()).unwrap_or_default();
    // Alfred peut écrire après l’appel (les dossiers d’une session reprise) : seule la première valeur compte.
    let scripted = said.split_once("APPEL ").and_then(|(_, call)| serde_json::Deserializer::from_str(call.trim()).into_iter::<Value>().next()?.ok());
    // Le sous-agent lancé par une demande `PUIS-ATTENDS` est attendu (`wait_agent`) dans la même réponse.
    let spawned = last["output"].as_str().and_then(|output| serde_json::from_str::<Value>(output).ok()?["agent_id"].as_str().map(str::to_owned));
    let awaited = spawned.filter(|_| body["input"].to_string().contains("PUIS-ATTENDS"));
    let (mut parts, pause) = if asked && said.contains("Tes sous-agents ont fini") {
        // Le réveil cite la mission des sous-agents : elle n’est pas rejouée.
        (vec![message(format!("msg_{call}"), "pong".into()), completed(call)], 0)
    } else if let Some(id) = awaited {
        let item = json!({
            "type": "function_call", "name": "wait_agent", "namespace": "multi_agent_v1",
            "arguments": wait_arguments(&body["tools"], &id).to_string(), "call_id": format!("call_{call}"),
        });
        (vec![event("response.output_item.done", json!({ "item": item })), completed(call)], 0)
    } else if let (true, Some(wanted)) = (asked, &scripted) {
        let item = json!({
            "type": "function_call", "name": wanted["tool"], "namespace": wanted["namespace"], "arguments": wanted["input"].to_string(),
            "call_id": format!("call_{call}"),
        });
        (vec![event("response.output_item.done", json!({ "item": item })), completed(call)], 0)
    } else if let (true, Some((_, command))) = (asked, said.split_once("COMMANDE ")) {
        // Alfred peut écrire après la demande : la commande tient sur sa ligne.
        (shell(command.lines().next().unwrap_or_default().trim()), 0)
    } else if asked && text.contains("JETON") {
        (shell("echo \"JETON=$ALFRED_SDK_TOKEN CLI=$(command -v alfred)\""), 0)
    } else if asked && text.contains("LENT") {
        let id = format!("msg_{call}");
        let added = json!({ "item": { "type": "message", "role": "assistant", "id": id, "content": [] } });
        let mut parts = vec![event("response.output_item.added", added)];
        parts.extend((0..300).map(|index| {
            event("response.output_text.delta", json!({ "item_id": id, "output_index": 0, "content_index": 0, "delta": format!("mot{index} ") }))
        }));
        parts.push(message(id, "fin".into()));
        parts.push(completed(call));
        (parts, 50)
    } else {
        // Le résultat d’un outil revient dans la réponse.
        let reply = if last["type"] == "function_call_output" { last["output"].to_string() } else { "pong".into() };
        (vec![message(format!("msg_{call}"), reply), completed(call)], 0)
    };
    parts.insert(0, created);
    // Un vrai modèle met au moins ce temps à répondre.
    tokio::time::sleep(Duration::from_millis(250)).await;
    let stream = futures_util::stream::iter(parts).then(move |part| async move {
        tokio::time::sleep(Duration::from_millis(pause)).await;
        Ok::<_, std::convert::Infallible>(part)
    });
    ([("content-type", "text/event-stream")], axum::body::Body::from_stream(stream))
}

struct Chat {
    state: Arc<AppState>,
    events: tokio::sync::broadcast::Receiver<crate::kernel::events::AppEvent>,
    handle: String,
    session: String,
    token: String,
}

impl Chat {
    async fn open(state: &Arc<AppState>, conversation: &str, cwd: &std::path::Path, resume: Option<&str>) -> Self {
        let events = state.events.subscribe();
        let args = json!({
            "provider": "codex", "cwd": cwd, "conversation": conversation, "model": "m", "autonomy": "auto",
            "resumeSessionId": resume,
        });
        let before = Instant::now();
        let opened = session::start(state, &args, Output::Events).await.unwrap_or_else(|error| panic!("{}", error.message));
        println!("{conversation} ouverte en {} ms", before.elapsed().as_millis());
        let token = state.agent_tokens.lock().unwrap().iter().find(|(_, known)| *known == conversation).unwrap().0.clone();
        let text = |key: &str| opened[key].as_str().unwrap().to_owned();
        Self { state: state.clone(), events, handle: text("handle"), session: text("sessionId"), token }
    }

    async fn call(&self, command: &str, extra: Value) -> Value {
        let mut args = json!({ "handle": self.handle });
        for (key, value) in extra.as_object().unwrap() {
            args[key] = value.clone();
        }
        session::handle(&self.state, command, &args).await.unwrap().unwrap()
    }

    async fn until(&mut self, done: impl Fn(&Value) -> bool) -> String {
        let mut text = String::new();
        loop {
            let event = tokio::time::timeout(Duration::from_secs(30), self.events.recv()).await.expect("délai").unwrap();
            if event.name != "agent:event" || event.payload["session"] != self.handle.as_str() {
                continue;
            }
            assert_ne!(event.payload["type"], "error", "{}", event.payload);
            if event.payload["type"] == "message" {
                text = event.payload["content"].as_str().unwrap_or_default().to_owned();
            }
            if done(&event.payload) {
                return text;
            }
        }
    }

    /// Attend deux secondes sans événement : ce qui précède est fini.
    async fn until_quiet(&mut self) {
        while tokio::time::timeout(Duration::from_secs(2), self.events.recv()).await.is_ok() {}
    }

    async fn ask(&mut self, text: &str) -> String {
        self.call("agents.send", json!({ "text": text })).await;
        self.until(|event| event["status"] == "idle").await
    }
}

/// Nombre de `codex app-server` lancés depuis ce `CODEX_HOME`.
fn app_servers(home: &std::path::Path) -> usize {
    app_server_pids(home).len()
}

fn app_server_pids(home: &std::path::Path) -> Vec<String> {
    let found = std::process::Command::new("pgrep").args(["-f", "codex app-server"]).output().unwrap();
    String::from_utf8_lossy(&found.stdout)
        .lines()
        .filter(|pid| {
            let env = std::process::Command::new("ps").args(["eww", "-o", "command=", "-p", pid]).output().unwrap();
            String::from_utf8_lossy(&env.stdout).contains(&home.to_string_lossy().to_string())
        })
        .map(str::to_owned)
        .collect()
}

/// `CODEX_HOME` à part, dont le modèle est le faux modèle de l’essai.
pub(super) async fn scripted_codex(root: &std::path::Path) -> std::path::PathBuf {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let model = format!("http://{}/v1", listener.local_addr().unwrap());
    let app = axum::Router::new()
        .route("/v1/responses", axum::routing::post(responses))
        .route("/v1/models", axum::routing::get(|| async { axum::Json(json!({ "data": [], "models": [] })) }));
    tokio::spawn(async move { axum::serve(listener, app).await });
    let home = root.join("codex-home");
    std::fs::create_dir_all(&home).unwrap();
    let config = format!(
        "model = \"m\"\nmodel_provider = \"faux\"\n\n[model_providers.faux]\nname = \"Faux\"\nbase_url = \"{model}\"\nwire_api = \"responses\"\n"
    );
    std::fs::write(home.join("config.toml"), config).unwrap();
    std::env::set_var("CODEX_HOME", &home);
    home
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai codex du poste"]
async fn conversations_share_one_app_server_and_keep_their_own_token() {
    let dir = tempfile::tempdir().unwrap();
    let _servers = Servers;
    let root = dir.path().canonicalize().unwrap();
    let home = scripted_codex(&root).await;
    let state = AppState::new(&root.join("data")).unwrap();
    let _ = state.server.set(ServerInfo { port: 9 });
    let folder = |name: &str| {
        let path = root.join(name);
        std::fs::create_dir_all(&path).unwrap();
        path
    };
    let (first_dir, second_dir) = (folder("un"), folder("deux"));

    // Deux conversations, deux dossiers, un seul processus ; chaque commande a le jeton de la sienne.
    let mut first = Chat::open(&state, "c1", &first_dir, None).await;
    let mut second = Chat::open(&state, "c2", &second_dir, None).await;
    assert_eq!(app_servers(&home), 1);
    assert_ne!(first.token, second.token);
    for chat in [&mut first, &mut second] {
        let reply = chat.ask("JETON").await;
        assert!(reply.contains(&format!("JETON={} CLI=/", chat.token)), "{reply}");
    }

    // Arrêtée au milieu d’un texte, la session prend le message suivant ; l’autre conversation ne voit rien.
    first.call("agents.send", json!({ "text": "LENT" })).await;
    first.until(|event| event["type"] == "message").await;
    let before = Instant::now();
    assert_eq!(first.call("agents.cancel", json!({})).await, json!({ "interrupted": true }));
    first.until(|event| event["status"] == "idle").await;
    println!("arrêt confirmé en {} ms", before.elapsed().as_millis());
    assert_eq!(first.ask("encore").await, "pong");
    println!("réponse suivante {} ms après l’arrêt (dont 250 ms de modèle)", before.elapsed().as_millis());
    assert_eq!(second.ask("encore").await, "pong");

    // Fermée au milieu d’une réponse, puis rouverte aussitôt : elle reprend son fil avec son nouveau jeton.
    first.call("agents.send", json!({ "text": "LENT" })).await;
    first.until(|event| event["type"] == "message").await;
    let before = Instant::now();
    first.call("agents.close", json!({})).await;
    let mut again = Chat::open(&state, "c1", &first_dir, Some(&first.session)).await;
    println!("fermée puis rouverte en {} ms", before.elapsed().as_millis());
    assert_eq!(again.session, first.session);
    assert_ne!(again.token, first.token);
    let reply = again.ask("JETON").await;
    assert!(reply.contains(&format!("JETON={}", again.token)), "{reply}");
    assert_eq!(second.ask("encore").await, "pong");
    assert_eq!(app_servers(&home), 1);

    // Sans emprunt, le processus s’arrête.
    again.call("agents.close", json!({})).await;
    second.call("agents.close", json!({})).await;
    let before = Instant::now();
    while app_servers(&home) > 0 {
        assert!(before.elapsed() < Duration::from_secs(10), "un codex app-server sans conversation tourne encore");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Codex ne répond plus du tout (processus gelé) au milieu d’une réponse : « Arrêter » et la fermeture rendent la main en
/// quelques secondes, et la conversation repart. Avant, l’arrêt attendait 30 s, et le message suivant avec lui.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai codex du poste"]
async fn a_frozen_codex_does_not_hold_the_stop_nor_the_next_message() {
    let dir = tempfile::tempdir().unwrap();
    let _servers = Servers;
    let root = dir.path().canonicalize().unwrap();
    let home = scripted_codex(&root).await;
    let state = AppState::new(&root.join("data")).unwrap();
    let _ = state.server.set(ServerInfo { port: 9 });
    let mut chat = Chat::open(&state, "gel", &root, None).await;
    chat.call("agents.send", json!({ "text": "LENT" })).await;
    chat.until(|event| event["type"] == "message").await;
    let frozen = app_server_pids(&home);
    let signal = |name: &str| frozen.iter().for_each(|pid| drop(std::process::Command::new("kill").args([name, pid]).status()));
    assert!(!frozen.is_empty());
    signal("-STOP");
    let before = Instant::now();
    let answer = chat.call("agents.cancel", json!({})).await;
    let stopped = before.elapsed();
    chat.call("agents.close", json!({})).await;
    let closed = before.elapsed();
    println!("arrêt rendu en {} ms, fermeture en {} ms", stopped.as_millis(), closed.as_millis());
    assert_eq!(answer, json!({ "interrupted": false }));
    assert!(stopped < Duration::from_secs(6) && closed < Duration::from_secs(16), "{stopped:?} {closed:?}");
    // Codex reste gelé : la conversation suivante a un serveur neuf.
    let mut again = Chat::open(&state, "gel", &root, None).await;
    assert_eq!(again.ask("encore").await, "pong");
    println!("réponse suivante {} ms après la demande d’arrêt", before.elapsed().as_millis());
    signal("-KILL");
}

/// Sous-agent natif de Codex : il reçoit la règle des ordres, lance ce qu’on lui confie, et le skill d’un agent lui reste
/// fermé (AP-82). Le vrai `codex`, un faux modèle.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai codex du poste"]
async fn a_native_sub_agent_gets_the_rule_and_runs_its_task() {
    let dir = tempfile::tempdir().unwrap();
    let _servers = Servers;
    let root = dir.path().canonicalize().unwrap();
    scripted_codex(&root).await;
    let state = AppState::new(&root.join("data")).unwrap();
    let _ = state.server.set(ServerInfo { port: 9 });
    let work = root.join("travail");
    std::fs::create_dir_all(&work).unwrap();
    let asked = root.join("demande.txt");
    let mut chat = Chat::open(&state, "fil-codex", &work, None).await;

    // Le sous-agent natif reçoit la règle à son départ, et lance ce qu’on lui confie.
    let spawn = |command: String| {
        format!("APPEL {}", json!({ "tool": "spawn_agent", "namespace": "multi_agent_v1", "input": { "message": format!("ENFANT COMMANDE {command}") } }))
    };
    let calls = ASKED.lock().unwrap().len();
    chat.call("agents.send", json!({ "text": spawn(format!("touch {}", asked.display())) })).await;
    let before = Instant::now();
    while !asked.exists() {
        assert!(before.elapsed() < Duration::from_secs(20), "la commande confiée est refusée au sous-agent");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let child = ASKED.lock().unwrap()[calls..].iter().find(|body| last_input(body).to_string().contains("ENFANT COMMANDE")).cloned().expect("sous-agent");
    assert!(child.to_string().contains("Qui te donne des ordres"), "le sous-agent n’a pas reçu la règle");

    // Le skill donné à un agent n’est pas fermé au sous-agent d’Alfred (AP-93).
    let space = crate::kernel::space::Space::open_or_create(&root.join("espace"), Some("Essai")).unwrap();
    std::fs::create_dir_all(space.root.join("skills/courrier")).unwrap();
    std::fs::write(space.root.join("skills/courrier/SKILL.md"), "---\nname: courrier\ndescription: Lit les mails\n---\nLance `courrier`.\n").unwrap();
    state.set_space(Some(space));
    crate::agents::agent_roster::save_by_user(&state, &json!({ "id": "mails", "name": "Mails", "mission": "Essai.", "skills": ["courrier"] })).unwrap();
    chat.until_quiet().await;
    chat.call("agents.send", json!({ "text": spawn(format!("cat {}", root.join("espace/skills/courrier/SKILL.md").display())) })).await;
    let before = Instant::now();
    while !ASKED.lock().unwrap().iter().any(|body| last_input(body).to_string().contains("Lance `courrier`")) {
        assert!(before.elapsed() < Duration::from_secs(20), "le skill d’un agent est fermé au sous-agent");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    // Fini après la réponse : Alfred rend le résultat à la conversation, que Codex ne relance pas. Encore au travail, la
    // fermer l’arrête (AP-87).
    chat.until_quiet().await;
    let sleep = |seconds: u32| format!("sleep {seconds}.{}", std::process::id());
    let running = |command: &str| std::process::Command::new("pgrep").args(["-f", &format!("^{command}")]).output().is_ok_and(|found| !found.stdout.is_empty());
    chat.call("agents.send", json!({ "text": spawn(sleep(3)) })).await;
    chat.until(|event| event["status"] == "idle").await;
    chat.until(|event| event["type"] == "task" && event["kind"] == "agent" && event["status"] == "completed").await;
    let answered = tokio::time::timeout(Duration::from_secs(5), chat.until(|event| event["type"] == "message")).await;
    assert!(answered.is_ok(), "le résultat du sous-agent ne revient pas à la conversation");
    chat.until(|event| event["status"] == "idle").await;
    let woken = ASKED.lock().unwrap().iter().rev().find(|body| last_input(body).to_string().contains("Tes sous-agents ont fini")).cloned();
    assert!(woken.is_some_and(|body| last_input(&body).to_string().contains("Leurs résultats")), "le résultat ne revient pas");
    let long = sleep(900);
    chat.call("agents.send", json!({ "text": spawn(long.clone()) })).await;
    chat.until(|event| event["status"] == "idle").await;
    let before = Instant::now();
    while !running(&long) {
        assert!(before.elapsed() < Duration::from_secs(15), "le sous-agent ne lance pas sa commande");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    chat.call("agents.close", json!({})).await;
    let before = Instant::now();
    while running(&long) {
        assert!(before.elapsed() < Duration::from_secs(5), "le sous-agent travaille encore après l’arrêt");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Règles de travail (AP-88) avec le vrai `codex` et un faux modèle : la commande `alfred agent_rules` passe dans Codex,
/// la règle est gardée, et une session neuve de l’agent la reçoit dans ses consignes. Le binaire d’Alfred relance la CLI :
/// `cargo build && ALFRED_TEST_EXE=$PWD/target/debug/alfred cargo test --lib agents::tests_codex::the_agent_keeps -- --ignored --nocapture`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai codex du poste"]
async fn the_agent_keeps_a_rule_through_codex() {
    let dir = tempfile::tempdir().unwrap();
    let _servers = Servers;
    let root = dir.path().canonicalize().unwrap();
    scripted_codex(&root).await;
    let state = AppState::new(&root.join("data")).unwrap();
    let space = crate::kernel::space::Space::open_or_create(&root.join("espace"), Some("Essai")).unwrap();
    let work = space.root.clone();
    state.set_space(Some(space));
    crate::entry::server::start(state.clone()).await.unwrap();
    crate::agents::agent_roster::save_by_user(&state, &json!({ "id": "jira", "name": "Jira", "mission": "Gère les tickets.", "skills": [] })).unwrap();
    let open = async |conversation: &str| {
        let bound = crate::agents::agent_roster::bind(&state, conversation, "jira").unwrap();
        let events = state.events.subscribe();
        let args = json!({ "provider": "codex", "cwd": work, "spaceDir": work, "conversation": conversation, "model": "m", "autonomy": "auto", "instructions": bound["instructions"] });
        let opened = session::start(&state, &args, Output::Events).await.unwrap_or_else(|error| panic!("{}", error.message));
        let text = |key: &str| opened[key].as_str().unwrap().to_owned();
        Chat { state: state.clone(), events, handle: text("handle"), session: text("sessionId"), token: String::new() }
    };
    let mut chat = open("fil-regles-codex").await;
    chat.call("agents.send", json!({ "text": "COMMANDE alfred agent_rules --add 'Un ticket fini passe toujours à Done.'", "clientId": uuid::Uuid::new_v4().to_string() })).await;
    let reply = chat.until(|event| event["status"] == "idle").await;
    println!("réponse : {reply}");
    let rules = crate::agents::agent_rules::read(&state.space().unwrap(), "jira");
    assert_eq!(rules, "- Un ticket fini passe toujours à Done.", "{reply}");
    chat.call("agents.close", json!({})).await;
    // Une session neuve de l’agent : la règle est dans les consignes que le modèle reçoit.
    let calls = ASKED.lock().unwrap().len();
    let mut again = open("fil-regles-codex-2").await;
    assert_eq!(again.ask("encore").await, "pong");
    let sent = ASKED.lock().unwrap()[calls..].iter().map(Value::to_string).collect::<String>();
    assert!(sent.contains("Un ticket fini passe toujours à Done."), "la règle n’est pas dans les consignes envoyées au modèle");
    again.call("agents.close", json!({})).await;
}

/// Réveils demandés à Codex qui citent `tag`.
fn wakes(tag: &str) -> Vec<String> {
    let asked = ASKED.lock().unwrap();
    let inputs = asked.iter().map(last_input).filter(|input| input["role"] == "user").map(|input| input.to_string());
    inputs.filter(|input| input.contains("Tes sous-agents ont fini") && input.contains(tag)).collect()
}

async fn woken(tag: &str) {
    let before = Instant::now();
    while wakes(tag).is_empty() {
        assert!(before.elapsed() < Duration::from_secs(20), "{tag} : le résultat du sous-agent est perdu");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Lance un sous-agent qui finit après `seconds` en disant `tag`, et attend la fin de la réponse.
async fn spawn_child(chat: &mut Chat, seconds: u32, tag: &str, then: &str) {
    let input = json!({ "message": format!("ENFANT COMMANDE sleep {seconds}; echo {tag}") });
    let call = json!({ "tool": "spawn_agent", "namespace": "multi_agent_v1", "input": input });
    chat.call("agents.send", json!({ "text": format!("APPEL {call} {then}") })).await;
    chat.until(|event| event["status"] == "idle").await;
}

/// Un sous-agent fini pendant une réponse n’est ni perdu, ni rendu deux fois ; « Arrêter » ne réveille pas (AP-138).
/// Le vrai `codex`, un faux modèle : `cargo test --lib agents::tests_codex::a_sub_agent_result -- --ignored --nocapture`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai codex du poste"]
async fn a_sub_agent_result_is_told_once_and_never_lost() {
    let dir = tempfile::tempdir().unwrap();
    let _servers = Servers;
    let root = dir.path().canonicalize().unwrap();
    scripted_codex(&root).await;
    let state = AppState::new(&root.join("data")).unwrap();
    let _ = state.server.set(ServerInfo { port: 9 });
    let work = root.join("travail");
    std::fs::create_dir_all(&work).unwrap();
    let tag = |name: &str| format!("fini-{name}-{}", std::process::id());

    // Au repos : rendu tout de suite.
    let mut chat = Chat::open(&state, "reveil-repos", &work, None).await;
    let rest = tag("repos");
    spawn_child(&mut chat, 3, &rest, "").await;
    woken(&rest).await;
    chat.until_quiet().await;
    assert_eq!(wakes(&rest).len(), 1);

    // Deux sous-agents finis pendant une autre demande : rien pendant elle, un seul réveil après.
    let mut chat = Chat::open(&state, "reveil-occupe", &work, None).await;
    let (first, second) = (tag("premier"), tag("second"));
    spawn_child(&mut chat, 6, &first, "").await;
    spawn_child(&mut chat, 6, &second, "").await;
    chat.call("agents.send", json!({ "text": "LENT" })).await;
    chat.until(|event| event["status"] == "idle").await;
    assert!(wakes(&first).is_empty() && wakes(&second).is_empty());
    woken(&first).await;
    chat.until_quiet().await;
    assert_eq!(wakes(&first).len(), 1);
    assert_eq!(wakes(&first), wakes(&second));

    // Un message envoyé dès la fin de la réponse passe avant le réveil, sans erreur de second tour.
    let mut chat = Chat::open(&state, "reveil-message", &work, None).await;
    let queued = tag("message");
    spawn_child(&mut chat, 3, &queued, "").await;
    chat.call("agents.send", json!({ "text": "LENT" })).await;
    chat.until(|event| event["status"] == "idle").await;
    let calls = ASKED.lock().unwrap().len();
    chat.ask("encore").await;
    assert!(last_input(&ASKED.lock().unwrap()[calls]).to_string().contains("encore"), "le réveil est passé devant");
    woken(&queued).await;
    chat.until_quiet().await;
    assert_eq!(wakes(&queued).len(), 1);

    // Lu par `wait_agent` : pas de second compte rendu.
    let mut chat = Chat::open(&state, "reveil-attendu", &work, None).await;
    let read = tag("attendu");
    spawn_child(&mut chat, 2, &read, "PUIS-ATTENDS").await;
    chat.until_quiet().await;
    chat.until_quiet().await;
    assert!(wakes(&read).is_empty(), "le résultat déjà lu est rendu une seconde fois");

    // « Arrêter » après la fin du sous-agent : aucun réveil.
    let mut chat = Chat::open(&state, "reveil-arret", &work, None).await;
    let stopped = tag("arret");
    spawn_child(&mut chat, 2, &stopped, "").await;
    chat.call("agents.send", json!({ "text": "LENT" })).await;
    chat.until(|event| event["type"] == "message").await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    chat.call("agents.cancel", json!({})).await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert!(wakes(&stopped).is_empty(), "un tour arrêté a été réveillé");
}

/// Une commande encore en cours à la fin du tour reste vivante : sa trace est gardée, sa fin réveille l’agent avec sa
/// sortie, et « Arrêter » ne relance rien (AP-151). Le vrai `codex`, un faux modèle :
/// `cargo test --lib agents::tests_codex::a_background_command -- --ignored --nocapture`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai codex du poste"]
async fn a_background_command_outlives_its_turn_and_wakes_the_agent() {
    let dir = tempfile::tempdir().unwrap();
    let _servers = Servers;
    let root = dir.path().canonicalize().unwrap();
    scripted_codex(&root).await;
    let state = AppState::new(&root.join("data")).unwrap();
    let _ = state.server.set(ServerInfo { port: 9 });
    let space = crate::kernel::space::Space::open_or_create(&root.join("espace"), Some("Essai")).unwrap();
    state.set_space(Some(space.clone()));
    let work = root.join("travail");
    std::fs::create_dir_all(&work).unwrap();
    let traces = || -> Vec<String> {
        let db = space.open_database().unwrap();
        let mut statement = db.prepare("SELECT status FROM _alfred_agent_watches").unwrap();
        let rows = statement.query_map([], |row| row.get(0)).unwrap();
        rows.collect::<Result<_, _>>().unwrap()
    };
    let follow = |seconds: u32, tag: &str| {
        let input = json!({ "cmd": format!("sleep {seconds}; echo {tag}"), "yield_time_ms": 500 });
        format!("APPEL {}", json!({ "tool": "exec_command", "input": input }))
    };

    let mut chat = Chat::open(&state, "suivi", &work, None).await;
    let tag = format!("fini-suivi-{}", std::process::id());
    chat.call("agents.send", json!({ "text": follow(6, &tag) })).await;
    chat.until(|event| event["type"] == "task" && event["background"] == true && event["status"] == "running").await;
    chat.until(|event| event["status"] == "idle").await;
    assert_eq!(traces(), ["running"]);
    chat.until(|event| event["type"] == "task" && event["status"] == "completed").await;
    chat.until(|event| event["status"] == "idle").await;
    let woken = ASKED.lock().unwrap().iter().map(last_input).filter(|input| input["role"] == "user").map(|input| input.to_string())
        .filter(|input| input.contains("Tes commandes de fond ont fini") && input.contains(&tag)).count();
    assert_eq!(woken, 1, "la fin de la commande ne revient pas à la conversation");
    assert!(traces().is_empty());

    // « Arrêter » : la commande meurt avec la session, rien ne relance. Une fermeture sans geste : « perdu ».
    for (conversation, fate, left) in [("arrete", "drop", vec![]), ("perdu", "lost", vec!["fired".to_string()])] {
        let mut chat = Chat::open(&state, conversation, &work, None).await;
        chat.call("agents.send", json!({ "text": follow(30, conversation) })).await;
        chat.until(|event| event["status"] == "idle").await;
        assert_eq!(traces(), ["running"]);
        chat.call("agents.close", json!({ "tasks": fate })).await;
        assert_eq!(traces(), left);
    }
}
