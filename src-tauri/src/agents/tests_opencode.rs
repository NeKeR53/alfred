//! Serveur OpenCode partagé : le vrai `opencode` du poste, dans des dossiers à lui, avec un faux modèle scripté (aucun
//! compte, aucun réseau). Ignoré par défaut, comme `tests_reel`. Les essais changent l’environnement du processus :
//! un à la fois.
//! `cargo test --lib agents::tests_opencode -- --ignored --nocapture --test-threads=1`.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::response::IntoResponse;
use futures_util::StreamExt;
use serde_json::{json, Value};

use super::session;
use super::Output;
use crate::kernel::state::{AppState, ServerInfo};

static CALLS: AtomicUsize = AtomicUsize::new(0);
/// Outils que le faux modèle a reçus dans sa dernière requête.
static TOOLS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Arrête les serveurs de l’essai, même s’il échoue.
pub(super) struct Servers;

impl Drop for Servers {
    fn drop(&mut self) {
        super::shutdown();
    }
}

fn chunk(delta: Value, finish: Option<&str>) -> String {
    let choice = json!({ "index": 0, "delta": delta, "finish_reason": finish });
    format!("data: {}\n\n", json!({ "id": "c", "object": "chat.completion.chunk", "created": 1, "model": "m", "choices": [choice] }))
}

/// Réponse du faux modèle : le mot clé du dernier message choisit l’outil.
async fn completion(axum::Json(body): axum::Json<Value>) -> impl IntoResponse {
    let call = CALLS.fetch_add(1, Ordering::SeqCst);
    let last = body["messages"].as_array().and_then(|messages| messages.last()).cloned().unwrap_or_default();
    let asked = last["role"] == "user";
    let text = last.to_string();
    let tool = |name: &str, input: Value| {
        let function = json!({ "name": name, "arguments": input.to_string() });
        let calls = json!([{ "index": 0, "id": format!("call_{call}"), "type": "function", "function": function }]);
        vec![chunk(json!({ "role": "assistant", "tool_calls": calls }), None), chunk(json!({}), Some("tool_calls"))]
    };
    if let Ok(mut tools) = TOOLS.lock() {
        *tools = body["tools"].as_array().into_iter().flatten().filter_map(|tool| tool["function"]["name"].as_str()).map(String::from).collect();
    }
    let show = "echo \"JETON=$ALFRED_SDK_TOKEN SECRET=${OPENCODE_SERVER_PASSWORD:-aucun}\"";
    // `APPEL {"tool": …, "input": …}` : l’outil et ses arguments, tels quels.
    let scripted = last["content"].as_str().and_then(|content| content.split_once("APPEL ")).and_then(|(_, call)| {
        serde_json::Deserializer::from_str(call.trim()).into_iter::<Value>().next()?.ok()
    });
    let (parts, pause) = if let (true, Some(call)) = (asked, &scripted) {
        (tool(call["tool"].as_str().unwrap_or_default(), call["input"].clone()), 0)
    } else if asked && text.contains("JETON") {
        (tool("shell", json!({ "command": show })), 0)
    } else if asked && text.contains("SUIVI") {
        (tool("shell", json!({ "command": "sleep 4; echo REPONSE-INVENTEE", "background": true })), 0)
    } else if asked && text.contains("FOND") {
        (tool("shell", json!({ "command": "sleep 397", "background": true })), 0)
    } else if asked && text.contains("DELEGUE") {
        (tool("subagent", json!({ "description": "essai", "prompt": "ENFANT", "agent": "general" })), 0)
    } else if asked && text.contains("ENFANT") {
        (tool("shell", json!({ "command": format!("{show} > enfant.txt") })), 0)
    } else if asked && text.contains("LENT") {
        ((0..300).map(|index| chunk(json!({ "role": "assistant", "content": format!("mot{index} ") }), None)).collect(), 50)
    } else {
        // Le résultat d’un outil revient dans la réponse.
        let reply = if last["role"] == "tool" { last["content"].to_string() } else { "pong".into() };
        (vec![chunk(json!({ "role": "assistant", "content": reply }), None), chunk(json!({}), Some("stop"))], 0)
    };
    // Un vrai modèle met au moins ce temps à répondre.
    tokio::time::sleep(Duration::from_millis(250)).await;
    let stream = futures_util::stream::iter(parts).then(move |part| async move {
        tokio::time::sleep(Duration::from_millis(pause)).await;
        Ok::<_, std::convert::Infallible>(part)
    });
    ([("content-type", "text/event-stream")], axum::body::Body::from_stream(stream))
}

/// Le vrai `opencode` du poste, avec ses dossiers dans `root` et le faux modèle `faux/m`.
pub(super) async fn scripted_opencode(root: &std::path::Path) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let model = format!("http://{}/v1", listener.local_addr().unwrap());
    let app = axum::Router::new().route("/v1/chat/completions", axum::routing::post(completion));
    tokio::spawn(async move { axum::serve(listener, app).await });
    // Le PATH du shell de connexion se lit avant de changer HOME.
    assert!(super::resolve_program("opencode").is_some());
    for name in ["XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_STATE_HOME", "XDG_CACHE_HOME"] {
        std::env::set_var(name, root.join(name));
    }
    std::env::set_var("HOME", root.join("home"));
    let provider = json!({
        "npm": "@ai-sdk/openai-compatible", "name": "Faux", "options": { "baseURL": model, "apiKey": "x" },
        "models": { "m": { "name": "m", "limit": { "context": 100_000, "output": 4000 } } },
    });
    std::env::set_var("OPENCODE_CONFIG_CONTENT", json!({ "provider": { "faux": provider } }).to_string());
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
        Self::open_as(state, conversation, cwd, resume, "auto").await
    }

    async fn open_as(state: &Arc<AppState>, conversation: &str, cwd: &std::path::Path, resume: Option<&str>, autonomy: &str) -> Self {
        let events = state.events.subscribe();
        let args = json!({
            "provider": "opencode", "cwd": cwd, "conversation": conversation, "model": "faux/m", "autonomy": autonomy,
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

    async fn ask(&mut self, text: &str) -> String {
        self.call("agents.send", json!({ "text": text })).await;
        self.until(|event| event["status"] == "idle").await
    }
}

/// Vrai si ce programme tourne, avec ces arguments exactement.
fn running(command: &str) -> bool {
    std::process::Command::new("pgrep").args(["-f", &format!("^{command}$")]).output().is_ok_and(|found| !found.stdout.is_empty())
}

/// AP-151 : la fin d’une commande de fond relance la session d’elle-même. Alfred n’envoie rien et reçoit la réponse,
/// après la tâche annoncée en arrière-plan puis finie.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai opencode du poste"]
async fn a_background_command_wakes_the_session_by_itself() {
    let dir = tempfile::tempdir().unwrap();
    let _servers = Servers;
    let root = dir.path().canonicalize().unwrap();
    scripted_opencode(&root).await;
    let state = AppState::new(&root.join("data")).unwrap();
    let _ = state.server.set(ServerInfo { port: 9 });
    let mut chat = Chat::open(&state, "c1", &root, None).await;

    let background = |event: &Value, status: &str| {
        event["type"] == "task" && event["background"] == true && event["status"] == status
    };
    chat.call("agents.send", json!({ "text": "SUIVI" })).await;
    let [running, idle, completed, woken] = <[AtomicBool; 4]>::default();
    chat.until(|event| {
        running.fetch_or(background(event, "running"), Ordering::SeqCst);
        idle.fetch_or(event["status"] == "idle", Ordering::SeqCst);
        running.load(Ordering::SeqCst) && idle.load(Ordering::SeqCst)
    })
    .await;
    let calls = CALLS.load(Ordering::SeqCst);

    // Plus rien n’est envoyé : la suite vient du harnais.
    let reply = chat
        .until(|event| {
            completed.fetch_or(background(event, "completed"), Ordering::SeqCst);
            woken.fetch_or(event["type"] == "message", Ordering::SeqCst);
            completed.load(Ordering::SeqCst) && woken.load(Ordering::SeqCst) && event["status"] == "idle"
        })
        .await;
    assert!(CALLS.load(Ordering::SeqCst) > calls, "le modèle n’a pas été rappelé");
    println!("réponse de réveil : {reply}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai opencode du poste"]
async fn conversations_share_one_server_and_keep_their_own_rights() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let model = format!("http://{}/v1", listener.local_addr().unwrap());
    let app = axum::Router::new().route("/v1/chat/completions", axum::routing::post(completion));
    tokio::spawn(async move { axum::serve(listener, app).await });
    let dir = tempfile::tempdir().unwrap();
    let _servers = Servers;
    let root = dir.path().canonicalize().unwrap();
    for name in ["XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_STATE_HOME", "XDG_CACHE_HOME"] {
        std::env::set_var(name, root.join(name));
    }
    let provider = json!({
        "npm": "@ai-sdk/openai-compatible", "name": "Faux", "options": { "baseURL": model, "apiKey": "x" },
        "models": { "m": { "name": "m", "limit": { "context": 100_000, "output": 4000 } } },
    });
    std::env::set_var("OPENCODE_CONFIG_CONTENT", json!({ "provider": { "faux": provider } }).to_string());
    let state = AppState::new(&root.join("data")).unwrap();
    let _ = state.server.set(ServerInfo { port: 9 });
    let folder = |name: &str| {
        let path = root.join(name);
        std::fs::create_dir_all(&path).unwrap();
        path
    };
    let (first_dir, second_dir) = (folder("un"), folder("deux"));

    // Deux conversations, deux dossiers, un seul serveur ; chaque commande a le jeton de la sienne.
    let mut first = Chat::open(&state, "c1", &first_dir, None).await;
    let mut second = Chat::open(&state, "c2", &second_dir, None).await;
    assert_eq!(super::opencode::addresses().len(), 1);
    assert_ne!(first.token, second.token);
    for chat in [&mut first, &mut second] {
        let reply = chat.ask("JETON").await;
        assert!(reply.contains(&format!("JETON={} SECRET=aucun", chat.token)), "{reply}");
    }

    // Un sous-agent a le jeton de la conversation qui l’a lancé.
    second.ask("DELEGUE").await;
    let child = second_dir.join("enfant.txt");
    for _ in 0..100 {
        if std::fs::read_to_string(&child).is_ok_and(|text| !text.is_empty()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let written = std::fs::read_to_string(&child).unwrap();
    assert_eq!(written.trim(), format!("JETON={} SECRET=aucun", second.token));

    // Sa fin relance la conversation : elle se termine avant la suite.
    while tokio::time::timeout(Duration::from_secs(1), second.events.recv()).await.is_ok() {}

    // Arrêtée au milieu d’un texte, la session prend le message suivant ; l’autre conversation ne le voit pas.
    first.call("agents.send", json!({ "text": "LENT" })).await;
    first.until(|event| event["type"] == "message").await;
    let before = Instant::now();
    assert_eq!(first.call("agents.cancel", json!({})).await, json!({ "interrupted": true }));
    first.until(|event| event["status"] == "idle").await;
    println!("arrêt confirmé en {} ms", before.elapsed().as_millis());
    assert_eq!(first.ask("encore").await, "pong");
    println!("réponse suivante {} ms après l’arrêt (dont 250 ms de modèle)", before.elapsed().as_millis());
    assert_eq!(first.call("agents.cancel", json!({})).await, json!({ "interrupted": false }));

    // Fermer une conversation tue sa commande de fond sans réveiller le modèle, et laisse l’autre travailler.
    first.ask("FOND").await;
    let before = Instant::now();
    while !running("sleep 397") {
        assert!(before.elapsed() < Duration::from_secs(3), "la commande de fond n’a pas démarré");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let before = Instant::now();
    first.call("agents.close", json!({})).await;
    println!("fermeture avec une commande de fond en {} ms", before.elapsed().as_millis());
    while running("sleep 397") {
        assert!(before.elapsed() < Duration::from_secs(3), "la commande de fond survit à sa conversation");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    println!("commande de fond arrêtée {} ms après la demande", before.elapsed().as_millis());
    let calls = CALLS.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(CALLS.load(Ordering::SeqCst), calls, "la conversation fermée s’est réveillée");
    assert_eq!(second.ask("encore").await, "pong");

    // Rouverte, elle reprend sa session sur le même serveur, avec un nouveau jeton.
    let mut again = Chat::open(&state, "c1", &first_dir, Some(&first.session)).await;
    assert_eq!(again.session, first.session);
    assert_ne!(again.token, first.token);
    assert!(again.ask("JETON").await.contains(&format!("JETON={}", again.token)));
    assert_eq!(super::opencode::addresses().len(), 1);

    // Un modèle inconnu est refusé, sans couper les conversations en cours.
    let args = json!({ "provider": "opencode", "cwd": first_dir, "conversation": "c3", "model": "faux/absent" });
    let refused = session::start(&state, &args, Output::Events).await.unwrap_err();
    assert_eq!(refused.detail, Some(json!({ "kind": "settings" })));
    assert_eq!(second.ask("encore").await, "pong");

    // Sans emprunt, les serveurs s’arrêtent : celui des conversations, et celui qui a tranché sur le modèle inconnu.
    let servers: Vec<String> = super::opencode::addresses()
        .iter()
        .map(|url| format!(".*opencode serve --hostname 127.0.0.1 --port {}", url.rsplit(':').next().unwrap()))
        .collect();
    assert!(servers.iter().any(|server| running(server)));
    again.call("agents.close", json!({})).await;
    second.call("agents.close", json!({})).await;
    let before = Instant::now();
    while servers.iter().any(|server| running(server)) {
        assert!(before.elapsed() < Duration::from_secs(10), "un serveur sans conversation tourne encore");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(super::opencode::addresses().is_empty());
}

#[cfg(target_os = "macos")]
fn skill(root: &std::path::Path, name: &str) -> std::path::PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("SKILL.md"), format!("---\nname: {name}\ndescription: skill {name}\n---\nCONTENU-{}\n", name.to_uppercase())).unwrap();
    dir
}

/// Résident (Mo) d’un serveur OpenCode et de ses enfants.
#[cfg(target_os = "macos")]
fn resident_mb(port: &str) -> u64 {
    let found = std::process::Command::new("pgrep").args(["-f", &format!("opencode serve --hostname 127.0.0.1 --port {port}")]).output().unwrap();
    String::from_utf8_lossy(&found.stdout)
        .lines()
        .filter_map(|pid| {
            let out = std::process::Command::new("ps").args(["-o", "rss=", "-p", pid.trim()]).output().ok()?;
            String::from_utf8_lossy(&out.stdout).trim().parse::<u64>().ok()
        })
        .max()
        .unwrap_or(0)
        / 1024
}

/// Agent à fiche avec un seul skill, dans le bac à sable d’OpenCode : l’outil `skill` donne le skill coché et refuse les
/// autres ; leurs fichiers sont fermés à ses outils et à ses commandes (AP-102) ; il n’écrit que dans ses dossiers. Sans aucune demande d’accord.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai opencode du poste"]
async fn an_enclosed_agent_has_only_its_skills_and_writes_only_in_its_folders() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let model = format!("http://{}/v1", listener.local_addr().unwrap());
    let app = axum::Router::new().route("/v1/chat/completions", axum::routing::post(completion));
    tokio::spawn(async move { axum::serve(listener, app).await });
    let dir = tempfile::tempdir().unwrap();
    let _servers = Servers;
    let root = dir.path().canonicalize().unwrap();
    for name in ["XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_STATE_HOME", "XDG_CACHE_HOME"] {
        std::env::set_var(name, root.join(name));
    }
    let home = root.join("home");
    std::env::set_var("HOME", &home);
    let provider = json!({
        "npm": "@ai-sdk/openai-compatible", "name": "Faux", "options": { "baseURL": model, "apiKey": "x" },
        "models": { "m": { "name": "m", "limit": { "context": 100_000, "output": 4000 } } },
    });
    std::env::set_var("OPENCODE_CONFIG_CONTENT", json!({ "provider": { "faux": provider } }).to_string());
    let state = AppState::new(&root.join("data")).unwrap();
    let _ = state.server.set(ServerInfo { port: 9 });
    let space = crate::kernel::space::Space::open_or_create(&root.join("espace"), Some("Essai")).unwrap();
    let skills = space.root.join("skills");
    let (meteo, secret) = (skill(&skills, "meteo"), skill(&skills, "secret"));
    let perso = skill(&home.join(".claude/skills"), "perso");
    let config = skill(&root.join("XDG_CONFIG_HOME/opencode/skills"), "cfg");
    let outside = root.join("hors");
    std::fs::create_dir_all(&outside).unwrap();
    let cwd = space.root.clone();
    state.set_space(Some(space));
    let saved = crate::agents::agent_roster::save_by_user(
        &state,
        &json!({ "name": "Veille", "mission": "Suit la météo.", "skills": ["meteo"], "provider": "opencode" }),
    )
    .unwrap();
    crate::agents::agent_roster::bind(&state, "c-veille", saved["id"].as_str().unwrap()).unwrap();

    let before = Instant::now();
    let mut chat = Chat::open_as(&state, "c-veille", &cwd, None, "workspace").await;
    let enclosed_start = before.elapsed();
    let call = |tool: &str, input: Value| format!("APPEL {}", json!({ "tool": tool, "input": input }));
    let path = |dir: &std::path::Path, file: &str| dir.join(file).to_string_lossy().to_string();

    // Le skill coché se lit ; les autres sont refusés par OpenCode, et leurs commandes par le bac à sable.
    let read = chat.ask(&call("read", json!({ "path": path(&meteo, "SKILL.md") }))).await;
    assert!(read.contains("CONTENU-METEO"), "{read}");
    for other in [&secret, &perso, &config] {
        let read = chat.ask(&call("read", json!({ "path": path(other, "SKILL.md") }))).await;
        // Refus de sa règle, ou de son bac à sable hors de l’espace.
        let refused = read.contains("permission.rejected") || read.contains("Unable to read");
        assert!(refused && !read.contains("CONTENU-"), "{read}");
        let shell = chat.ask(&call("shell", json!({ "command": format!("cat '{}'; echo code=$?", path(other, "SKILL.md")) }))).await;
        assert!(!shell.contains("CONTENU-") && shell.contains("Operation not permitted"), "{shell}");
    }
    // `grep` ne lit que le skill coché.
    let found = chat.ask(&call("grep", json!({ "pattern": "CONTENU", "path": skills.to_string_lossy() }))).await;
    assert!(found.contains("CONTENU-METEO") && !found.contains("CONTENU-SECRET"), "{found}");
    // L’outil `skill` d’OpenCode ouvre le skill coché, et lui seul.
    let given = chat.ask(&call("skill", json!({ "id": "meteo" }))).await;
    assert!(given.contains("CONTENU-METEO"), "{given}");
    for id in ["cfg", "perso", "secret"] {
        let refused = chat.ask(&call("skill", json!({ "id": id }))).await;
        assert!(!refused.contains("CONTENU-"), "{refused}");
        println!("skill {id} : {refused}");
    }

    // Écriture : dans son dossier et le dossier des échanges, pas dans un skill (lecture seule) ni ailleurs.
    let exchange = state.data_dir.join("echanges").join("c-veille");
    let script = format!(
        "echo a > '{}' && echo dossier=ok; echo b > '{}' && echo echanges=ok; echo c > '{}' || echo skill=refus; echo d > '{}' || echo hors=refus",
        path(&cwd, "note.txt"), path(&exchange, "capture.txt"), path(&meteo, "ajout.txt"), path(&outside, "fuite.txt"),
    );
    let written = chat.ask(&call("shell", json!({ "command": script }))).await;
    for expected in ["dossier=ok", "echanges=ok", "skill=refus", "hors=refus"] {
        assert!(written.contains(expected), "{expected} : {written}");
    }
    assert!(!meteo.join("ajout.txt").exists() && !outside.join("fuite.txt").exists());
    let edit = chat.ask(&call("write", json!({ "path": path(&meteo, "ajout.txt"), "content": "x" }))).await;
    assert!(edit.contains("permission.rejected"), "{edit}");

    // Un serveur par clôture : Alfred, dans ce mode, garde le serveur partagé, sans bac à sable.
    let enclosed = super::opencode::addresses();
    assert_eq!(enclosed.len(), 1);
    let before = Instant::now();
    let mut alfred = Chat::open(&state, "c-alfred", &cwd, None).await;
    let shared_start = before.elapsed();
    assert_eq!(super::opencode::addresses().len(), 2);
    let free = alfred.ask(&call("shell", json!({ "command": format!("cat '{}'", path(&secret, "SKILL.md")) }))).await;
    assert!(free.contains("CONTENU-SECRET"), "{free}");
    let port = |url: &String| url.rsplit(':').next().unwrap().to_string();
    let shared = super::opencode::addresses().into_iter().find(|url| !enclosed.contains(url)).unwrap();
    println!(
        "ouverture : clos {} ms, partagé {} ms ; résident : clos {} Mo, partagé {} Mo",
        enclosed_start.as_millis(), shared_start.as_millis(), resident_mb(&port(&enclosed[0])), resident_mb(&port(&shared)),
    );
    // Une deuxième conversation du même agent reprend son serveur.
    let mut again = Chat::open_as(&state, "c-veille", &cwd, None, "workspace").await;
    assert_eq!(super::opencode::addresses().len(), 2);
    let read = again.ask(&call("read", json!({ "path": path(&secret, "SKILL.md") }))).await;
    assert!(read.contains("permission.rejected"), "{read}");
    // Alfred, sans fiche, en « Seulement dans son dossier » : enfermé lui aussi, avec tous ses skills. Un autre dossier de
    // travail a son serveur, et ne change rien au premier.
    let other = root.join("projet");
    std::fs::create_dir_all(&other).unwrap();
    let mut limited = Chat::open_as(&state, "c-limite", &cwd, None, "workspace").await;
    let mut project = Chat::open_as(&state, "c-projet", &other, None, "workspace").await;
    assert_eq!(super::opencode::addresses().len(), 4);
    for (chat, mine, name) in [(&mut limited, &cwd, "limite"), (&mut project, &other, "projet")] {
        let (inside, outside) = (path(mine, &format!("{name}.txt")), path(&outside, &format!("{name}.txt")));
        let script = format!("echo a > '{inside}' && echo dossier=ok; echo b > '{outside}' || echo hors=refus; cat '{}'", path(&secret, "SKILL.md"));
        let written = chat.ask(&call("shell", json!({ "command": script }))).await;
        for expected in ["dossier=ok", "hors=refus", "CONTENU-SECRET"] {
            assert!(written.contains(expected), "{name}, {expected} : {written}");
        }
        chat.ask(&call("write", json!({ "path": outside, "content": "x" }))).await;
        assert!(std::path::Path::new(&inside).exists() && !std::path::Path::new(&outside).exists(), "{name}");
    }
    for chat in [&chat, &again, &alfred, &limited, &project] {
        chat.call("agents.close", json!({})).await;
    }
}

/// AP-97 : un agent d’OpenCode, sans « Services en ligne », garde un script, le lance et le met dans une automatisation, par
/// la vraie CLI `alfred`, dans chaque mode d’accord, depuis l’espace et depuis le dossier d’un passage. Puis le passage tourne.
/// `cargo build && ALFRED_TEST_EXE=$PWD/target/debug/alfred cargo test --lib agents::tests_opencode::a_kept -- --ignored --nocapture`.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai opencode du poste et la CLI alfred"]
async fn a_kept_script_runs_and_enters_an_automation() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let model = format!("http://{}/v1", listener.local_addr().unwrap());
    let app = axum::Router::new().route("/v1/chat/completions", axum::routing::post(completion));
    tokio::spawn(async move { axum::serve(listener, app).await });
    let dir = tempfile::tempdir().unwrap();
    let _servers = Servers;
    let root = dir.path().canonicalize().unwrap();
    // Node et opencode se cherchent dans le PATH du shell de connexion, lu avant de changer HOME.
    assert!(super::resolve_program("node").is_some());
    for name in ["XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_STATE_HOME", "XDG_CACHE_HOME"] {
        std::env::set_var(name, root.join(name));
    }
    std::env::set_var("HOME", root.join("home"));
    let provider = json!({
        "npm": "@ai-sdk/openai-compatible", "name": "Faux", "options": { "baseURL": model, "apiKey": "x" },
        "models": { "m": { "name": "m", "limit": { "context": 100_000, "output": 4000 } } },
    });
    std::env::set_var("OPENCODE_CONFIG_CONTENT", json!({ "provider": { "faux": provider } }).to_string());
    let state = AppState::new(&root.join("data")).unwrap();
    let space = crate::kernel::space::Space::open_or_create(&root.join("espace"), Some("Essai")).unwrap();
    let skill = space.root.join("skills/outlookessai/scripts");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(skill.join("../SKILL.md"), "---\nname: outlookessai\ndescription: Mails.\n---\n").unwrap();
    std::fs::write(skill.join("compteessai.py"), "import json, sys\nprint(json.dumps({'total': int(sys.argv[1])}))\n").unwrap();
    // Le cas d’AP-99 : un paquet Python à imports relatifs, rien d’installé.
    let package = space.root.join("skills/outlookessai/olkessai");
    std::fs::create_dir_all(&package).unwrap();
    for (name, text) in [("__init__.py", ""), ("boite.py", "MAILS = 5\n"), ("__main__.py", "import json, sys\nfrom .boite import MAILS\nprint(json.dumps({'total': MAILS, 'mots': sys.argv[1:]}))\n")] {
        std::fs::write(package.join(name), text).unwrap();
    }
    let cwd = space.root.clone();
    let passage = cwd.join(".alfred/automations/essai");
    std::fs::create_dir_all(&passage).unwrap();
    state.set_space(Some(space));
    crate::entry::server::start(state.clone()).await.unwrap();
    crate::skills::code_mode::testing::host(&state);
    crate::agents::agent_roster::save_by_user(
        &state,
        &json!({ "id": "outlook", "name": "Outlook", "mission": "Lit les mails.", "skills": ["outlookessai"], "provider": "opencode", "capabilities": ["automations"] }),
    )
    .unwrap();
    let shell = |command: String| format!("APPEL {}", json!({ "tool": "shell", "input": { "command": command } }));
    for (from, folder) in [("espace", &cwd), ("passage", &passage)] {
        for mode in ["auto", "ask", "workspace", "strict"] {
            let conversation = format!("c-{from}-{mode}");
            crate::agents::agent_roster::bind(&state, &conversation, "outlook").unwrap();
            let mut chat = Chat::open_as(&state, &conversation, folder, None, mode).await;
            let kept = chat.ask(&shell("alfred notebook_write --path scripts/releve.ts 'return (await api.skills.compteessai([input.n])).json;'".into())).await;
            assert!(kept.contains("saved"), "{conversation} : {kept}");
            let ran = chat.ask(&shell("alfred run scripts/releve.ts --input '{\"n\": 3}'".into())).await;
            assert!(ran.contains("total") && ran.contains('3'), "{conversation} : {ran}");
            for call in ["skills.olkessai([\"lis\"])", "run(\"python\", [\"-m\", \"olkessai\", \"lis\"])"] {
                chat.ask(&shell(format!("alfred notebook_write --path scripts/olk.ts 'return (await api.{call}).json;'"))).await;
                let ran = chat.ask(&shell("alfred run scripts/olk.ts".into())).await;
                assert!(ran.contains("lis") && ran.contains('5'), "{conversation}, {call} : {ran}");
            }
            // Une commande hors des skills : libre en « Ne jamais demander », jamais hors du bac à sable ailleurs.
            chat.ask(&shell("alfred notebook_write --path scripts/node.ts 'return (await api.run(\"node\", [\"-p\", \"40+2\"])).stdout;'".into())).await;
            let ran = chat.ask(&shell("alfred run scripts/node.ts".into())).await;
            assert!(ran.contains(if mode == "auto" { "42" } else { "bac à sable" }), "{conversation} : {ran}");
            let action = json!({ "name": conversation, "trigger": { "kind": "webhook" }, "action": { "kind": "steps", "steps": [
                { "function": "scripts/releve.ts", "input": { "n": 2 } },
                { "function": "scripts/releve.ts", "input": { "n": 5 }, "when": "$prev.total > 1" }
            ] } });
            let made = chat.ask(&shell(format!("alfred create_automation --json '{action}'"))).await;
            assert!(made.contains("active"), "{conversation} : {made}");
            chat.call("agents.close", json!({})).await;
            let done = crate::automations::handle(&state, "automations.runNow", &json!({ "id": conversation })).await.unwrap().unwrap();
            assert_eq!(done["output"]["total"], 5, "{conversation} : {done}");
            println!("{conversation} : gardé, lancé, automatisé, passage réussi");
        }
    }
}
