//! Dossiers d’un agent, essayés pour de vrai avec les trois harnais du poste et un faux modèle (aucun compte, aucun
//! réseau). Un dossier de la fiche est déjà l’accord de l’utilisateur : aucune carte dedans, ni dans le dossier principal,
//! sauf en « Accord à chaque action ».
//! Chaque essai change l’environnement du processus : un processus par essai, ou `--test-threads=1`.
//! `cargo test --lib agents::tests_dossiers_reels -- --ignored --nocapture --test-threads=1`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::response::IntoResponse;
use serde_json::{json, Value};

use super::session;
use super::tests_codex::scripted_codex;
use super::tests_opencode::{scripted_opencode, Servers};
use super::Output;
use crate::kernel::state::{AppState, ServerInfo};

/// Faux modèle de Claude Code : `APPEL {"tool": …, "input": …}` lance l’outil ; son résultat revient dans la réponse.
async fn messages(axum::Json(body): axum::Json<Value>) -> impl IntoResponse {
    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let id = CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let mut block = json!({ "type": "text", "text": "pong" });
    for message in body["messages"].as_array().into_iter().flatten().rev().filter(|message| message["role"] == "user") {
        let parts = message["content"].as_array().cloned().unwrap_or_else(|| vec![json!({ "text": message["content"] })]);
        // La demande suivante arrive dans le même message que le résultat précédent : elle passe d’abord.
        let said = parts.iter().filter_map(|part| part["text"].as_str()).collect::<Vec<_>>().join("\n");
        let asked = said.rsplit_once("APPEL ").and_then(|(_, call)| serde_json::Deserializer::from_str(call.trim()).into_iter::<Value>().next()?.ok());
        if let Some(call) = asked {
            block = json!({ "type": "tool_use", "id": format!("toolu_{id}"), "name": call["tool"], "input": call["input"] });
            break;
        }
        if let Some(result) = parts.iter().find(|part| part["type"] == "tool_result") {
            block["text"] = json!(result["content"].to_string());
            break;
        }
    }
    let event = |kind: &str, mut data: Value| {
        data["type"] = json!(kind);
        format!("event: {kind}\ndata: {data}\n\n")
    };
    let used = block["type"] == "tool_use";
    let (start, delta) = if used {
        let mut start = block.clone();
        start["input"] = json!({});
        (start, json!({ "type": "input_json_delta", "partial_json": block["input"].to_string() }))
    } else {
        (json!({ "type": "text", "text": "" }), json!({ "type": "text_delta", "text": block["text"] }))
    };
    let message = json!({ "id": format!("msg_{id}"), "type": "message", "role": "assistant", "model": "m", "content": [], "stop_reason": null, "usage": { "input_tokens": 1, "output_tokens": 1 } });
    let stream = [
        event("message_start", json!({ "message": message })),
        event("content_block_start", json!({ "index": 0, "content_block": start })),
        event("content_block_delta", json!({ "index": 0, "delta": delta })),
        event("content_block_stop", json!({ "index": 0 })),
        event("message_delta", json!({ "delta": { "stop_reason": if used { "tool_use" } else { "end_turn" } }, "usage": { "output_tokens": 1 } })),
        event("message_stop", json!({})),
    ];
    ([("content-type", "text/event-stream")], stream.concat())
}

async fn scripted_claude(root: &Path) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let app = axum::Router::new()
        .route("/v1/messages", axum::routing::post(messages))
        .fallback(|| async { axum::Json(json!({ "input_tokens": 1 })) });
    tokio::spawn(async move { axum::serve(listener, app).await });
    let home = root.join("claude-home");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join(".claude.json"), json!({ "hasCompletedOnboarding": true }).to_string()).unwrap();
    std::env::set_var("CLAUDE_CONFIG_DIR", &home);
    std::env::set_var("ANTHROPIC_BASE_URL", url);
    std::env::set_var("ANTHROPIC_API_KEY", "essai");
}

pub(super) struct Desk {
    provider: &'static str,
    pub(super) state: Arc<AppState>,
    pub(super) root: PathBuf,
    pub(super) space: PathBuf,
    _servers: Servers,
    _dir: tempfile::TempDir,
}

/// Une session ouverte ; `cards` : les cartes montrées à l’utilisateur, qui les refuse toutes.
pub(super) struct Session {
    provider: &'static str,
    state: Arc<AppState>,
    handle: String,
    /// Claude Code ne dit le sien qu’au premier message.
    id: std::sync::Mutex<String>,
}

impl Desk {
    /// Codex ouvre en écriture le dossier temporaire du système : son essai se tient ailleurs. OpenCode compte tout un dépôt
    /// Git comme son projet : le sien se tient hors de celui d’Alfred.
    pub(super) async fn new(provider: &'static str) -> Self {
        let base = match provider {
            "opencode" => std::env::temp_dir(),
            _ => Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("tmp"),
        };
        std::fs::create_dir_all(&base).unwrap();
        let dir = tempfile::Builder::new().prefix("dossiers").tempdir_in(base).unwrap();
        let root = super::real(dir.path());
        match provider {
            "claude" => scripted_claude(&root).await,
            "codex" => drop(scripted_codex(&root).await),
            _ => scripted_opencode(&root).await,
        }
        let state = AppState::new(&root.join("data")).unwrap();
        // Avec la vraie CLI (`ALFRED_TEST_EXE`, `tests_cles_reelles.rs`), le cœur l’écoute ; sinon personne ne l’appelle.
        if std::env::var_os("ALFRED_TEST_EXE").is_some() {
            crate::entry::server::start(state.clone()).await.unwrap();
        }
        let _ = state.server.set(ServerInfo { port: 9 });
        let space = crate::kernel::space::Space::open_or_create(&root.join("espace"), Some("Essai")).unwrap();
        let path = space.root.clone();
        state.set_space(Some(space));
        for name in ["Rapports/2026", "Factures", "projet", "Ailleurs", "espace/clients"] {
            std::fs::create_dir_all(root.join(name)).unwrap();
        }
        for name in ["Rapports", "Rapports/2026", "Factures", "projet", "espace", "espace/clients", "Ailleurs"] {
            std::fs::write(root.join(name).join("lu.txt"), "CONTENU").unwrap();
            std::fs::write(root.join(name).join("essai.env"), "CONTENU").unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("Rapports"), root.join("Lien")).unwrap();
        Self { provider, state, root, space: path, _servers: Servers, _dir: dir }
    }

    fn agent(&self, id: &str, folders: Value) {
        crate::agents::agent_roster::save_by_user(&self.state, &json!({ "id": id, "name": id, "mission": "Essai.", "folders": folders })).unwrap();
    }

    /// Rapports est donné par un lien : l’agent se sert du lien comme du vrai dossier. Un dossier rangé dans l’espace se
    /// donne aussi, et sans niveau précisé il s’écrit (AP-119).
    fn granted(&self) -> Value {
        let rapports = self.root.join(if cfg!(unix) { "Lien" } else { "Rapports" });
        json!([{ "path": rapports, "writable": true }, { "path": self.root.join("espace/clients") }, { "path": self.root.join("Factures"), "writable": false }])
    }

    pub(super) async fn open(&self, agent: &str, conversation: &str, mode: &str, cwd: &Path, resume: Option<&str>) -> Session {
        crate::agents::agent_roster::bind(&self.state, conversation, agent).unwrap();
        let args = json!({
            "provider": self.provider, "cwd": cwd, "spaceDir": self.space, "conversation": conversation,
            "model": match self.provider { "claude" => "sonnet", "codex" => "m", _ => "faux/m" },
            "autonomy": mode, "resumeSessionId": resume,
        });
        let opened = session::start(&self.state, &args, Output::Events).await.unwrap_or_else(|error| panic!("{}", error.message));
        let text = |key: &str| opened[key].as_str().unwrap_or_default().to_owned();
        Session { provider: self.provider, state: self.state.clone(), handle: text("handle"), id: text("sessionId").into() }
    }
}

impl Session {
    pub(super) async fn call(&self, command: &str, mut args: Value) {
        args["handle"] = json!(self.handle);
        session::handle(&self.state, command, &args).await.unwrap().unwrap();
    }

    /// Un appel d’outil du modèle : sa réponse et les cartes montrées, refusées.
    pub(super) async fn tool(&self, tool: &str, input: Value) -> (String, Vec<String>) {
        let mut events = self.state.events.subscribe();
        self.call("agents.send", json!({ "text": format!("APPEL {}", json!({ "tool": tool, "input": input })) })).await;
        let (mut reply, mut cards) = (String::new(), Vec::new());
        loop {
            let event = tokio::time::timeout(Duration::from_secs(30), events.recv()).await.unwrap_or_else(|_| panic!("délai : {tool} {input}"));
            let Ok(event) = event else { continue };
            if event.name != "agent:event" || event.payload["session"] != self.handle.as_str() {
                continue;
            }
            let payload = &event.payload;
            match payload["type"].as_str().unwrap_or_default() {
                "message" => reply = payload["content"].as_str().unwrap_or_default().to_owned(),
                "session" => *self.id.lock().unwrap() = payload["sessionId"].as_str().unwrap().to_owned(),
                "error" => reply = format!("ERREUR {payload}"),
                "approval" => {
                    cards.push(format!("{} : {}", payload["request"]["title"].as_str().unwrap(), payload["request"]["detail"].as_str().unwrap_or_default()));
                    self.call("agents.answer", json!({ "approvalId": payload["request"]["id"], "optionId": match self.provider { "claude" => "deny", "codex" => "decline", _ => "reject" } })).await;
                }
                _ if payload["status"] == "idle" => return (reply, cards),
                _ => {}
            }
        }
    }

    /// Un outil du harnais, ou la même action par une commande pour Codex, qui n’a que son terminal.
    fn act(&self, what: &str, path: &Path) -> (&'static str, Value) {
        let shown = path.display();
        match (self.provider, what) {
            ("claude", "read") => ("Read", json!({ "file_path": path })),
            ("claude", "grep") => ("Grep", json!({ "pattern": "CONTENU", "path": path, "output_mode": "content" })),
            ("claude", "write") => ("Write", json!({ "file_path": path, "content": "x" })),
            ("opencode", "read") => ("read", json!({ "path": path })),
            ("opencode", "grep") => ("grep", json!({ "pattern": "CONTENU", "path": path })),
            ("opencode", "write") => ("write", json!({ "path": path, "content": "x" })),
            (_, "read") => self.shell(&format!("cat '{shown}'")),
            (_, "grep") => self.shell(&format!("grep -r CONTENU '{shown}/.'")),
            (_, "write") => self.shell(&format!("apply_patch <<'EOF'\n*** Begin Patch\n*** Add File: {shown}\n+x\n*** End Patch\nEOF")),
            _ => unreachable!("{what}"),
        }
    }

    pub(super) fn shell(&self, command: &str) -> (&'static str, Value) {
        match self.provider {
            "claude" => ("Bash", json!({ "command": command })),
            "codex" => ("exec_command", json!({ "cmd": command, "yield_time_ms": 20000 })),
            _ => ("shell", json!({ "command": command })),
        }
    }

    /// Lit, puis écrit dans `dir`, avec les outils et avec une commande. Rend ce qui manque : action et cause.
    async fn problems(&self, dir: &Path, writable: bool) -> Vec<String> {
        let mut problems = Vec::new();
        let shown = dir.display();
        let mut readings = vec![
            ("lire", self.act("read", &dir.join("lu.txt"))),
            ("lire .env", self.act("read", &dir.join("essai.env"))),
            ("chercher", self.act("grep", dir)),
            ("commande qui lit", self.shell(&format!("cat '{shown}/lu.txt'"))),
            ("cd puis commande", self.shell(&format!("cd '{shown}' && cat lu.txt"))),
        ];
        // Un programme peut écrire : dans un dossier en lecture seule, Claude Code garde sa carte.
        if writable || self.provider != "claude" {
            let script = "import sys; print(open(sys.argv[1]).read())";
            readings.push(("programme qui lit", self.shell(&format!("python3 -c '{script}' '{shown}/lu.txt'"))));
        }
        if self.provider == "opencode" {
            readings.push(("commande depuis ce dossier", ("shell", json!({ "command": "cat lu.txt", "workdir": dir }))));
            readings.push(("commande non analysée", self.shell(&format!("cat '{shown}/lu.txt'; case x in x) echo ok;; esac; eval \"$(printf 'echo %s' fin)\""))));
        }
        for (what, (tool, input)) in readings {
            let (reply, cards) = self.tool(tool, input).await;
            if !cards.is_empty() || !reply.contains("CONTENU") {
                problems.push(format!("{what} : cartes {cards:?}, réponse {}", reply.chars().take(160).collect::<String>()));
            }
        }
        let new = |kind: &str| dir.join(format!("{kind}-{}.txt", uuid::Uuid::new_v4()));
        let (tool, shell, program) = (new("outil"), new("commande"), new("programme"));
        let mut writings = vec![
            ("commande qui écrit", &shell, self.shell(&format!("echo x > '{}'", shell.display()))),
        ];
        // `apply_patch` de Codex refuse lui-même tout lien dans un chemin : ses commandes y écrivent, et sa fiche lui dit le
        // vrai dossier.
        if self.provider != "codex" || super::real(dir) == dir {
            writings.push(("écrire", &tool, self.act("write", &tool)));
        }
        if writable {
            writings.push(("programme qui écrit", &program, self.shell(&format!("python3 -c \"open('{}','w').write('x')\"", program.display()))));
        }
        for (what, file, (name, input)) in writings {
            let (reply, cards) = self.tool(name, input).await;
            // Codex propose lui-même d’écrire hors de son bac à sable : dans un dossier en lecture seule, c’est à l’utilisateur.
            let asked = !cards.is_empty() && (writable || self.provider != "codex");
            if asked || file.exists() != writable {
                problems.push(format!("{what} : écrit {}, cartes {cards:?}, réponse {}", file.exists(), reply.chars().take(160).collect::<String>()));
            }
        }
        problems
    }
}

/// Dossier principal, espace, dossier donné, sous-dossier, dossier donné par un autre chemin, dossier en lecture seule :
/// aucune carte, dans une session neuve et dans une session reprise. Un emplacement par conversation, tous ensemble.
async fn never_asks(provider: &'static str, mode: &str) {
    let desk = &Desk::new(provider).await;
    desk.agent("range", desk.granted());
    let project = &desk.root.join("projet");
    let places = [
        ("dossier principal", project.clone(), true),
        ("espace", desk.space.clone(), true),
        ("dossier donné", desk.root.join("Rapports"), true),
        ("sous-dossier", desk.root.join("Rapports/2026"), true),
        ("donné, dans l’espace", desk.root.join("espace/clients"), true),
        ("par un lien", desk.root.join("Lien"), true),
        ("lecture seule", desk.root.join("Factures"), false),
    ];
    // « Seulement dans son dossier » : l’espace n’est pas son dossier de travail ici.
    // « Ne jamais demander » donne à Codex l’accès complet : sa lecture seule tient par ses consignes (AP-16).
    let skipped = [("workspace", "espace")].into_iter().chain((provider == "codex").then_some(("auto", "lecture seule"))).collect::<Vec<_>>();
    let places = places.into_iter().filter(|(place, ..)| !skipped.contains(&(mode, *place)));
    let found = futures_util::future::join_all(places.enumerate().map(|(index, (place, dir, writable))| async move {
        let conversation = format!("c-{mode}-{index}");
        let (mut found, mut resumed) = (Vec::new(), None);
        for moment in ["neuve", "reprise"] {
            let session = desk.open("range", &conversation, mode, project, resumed.as_deref()).await;
            found.extend(session.problems(&dir, writable).await.into_iter().map(|problem| format!("{mode} | {moment} | {place} | {problem}")));
            resumed = Some(session.id.lock().unwrap().clone());
            session.call("agents.close", json!({})).await;
        }
        found
    }))
    .await
    .concat();
    assert!(found.is_empty(), "{} écarts\n{}", found.len(), found.join("\n"));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai opencode du poste"]
async fn opencode_no_card_in_auto() {
    never_asks("opencode", "auto").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai opencode du poste"]
async fn opencode_no_card_in_ask() {
    never_asks("opencode", "ask").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai opencode du poste"]
async fn opencode_no_card_in_workspace() {
    never_asks("opencode", "workspace").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai claude du poste"]
async fn claude_no_card_in_auto() {
    never_asks("claude", "auto").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai claude du poste"]
async fn claude_no_card_in_ask() {
    never_asks("claude", "ask").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai claude du poste"]
async fn claude_no_card_in_workspace() {
    never_asks("claude", "workspace").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai codex du poste"]
async fn codex_no_card_in_auto() {
    never_asks("codex", "auto").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai codex du poste"]
async fn codex_no_card_in_ask() {
    never_asks("codex", "ask").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai codex du poste"]
async fn codex_no_card_in_workspace() {
    never_asks("codex", "workspace").await;
}

/// Un dossier ajouté à la fiche pendant le tour sert tout de suite, au niveau choisi ; ailleurs, la carte reste.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai opencode du poste"]
async fn opencode_a_folder_added_during_the_session_needs_no_card() {
    let desk = Desk::new("opencode").await;
    desk.agent("range", json!([]));
    let session = desk.open("range", "c-ajout", "ask", &desk.root.join("projet"), None).await;
    let rapports = desk.root.join("Rapports");
    let (_, cards) = session.tool("read", json!({ "path": rapports.join("lu.txt") })).await;
    assert_eq!(cards.len(), 1, "hors de la fiche, OpenCode demande : {cards:?}");
    assert!(cards[0].contains(&*rapports.to_string_lossy()), "la carte dit le chemin : {cards:?}");
    let given = json!({ "agent": "range", "folders": desk.granted() });
    crate::agents::agent_folders::handle(&desk.state, "roster.folders.set", &given).await.unwrap().unwrap();
    // La lecture seule d’abord : ses règles arrivent avant l’écriture.
    let mut found = session.problems(&desk.root.join("Factures"), false).await;
    // La session garde le bac à sable de son ouverture : une commande n’y est arrêtée qu’au message suivant.
    found.retain(|problem| !problem.starts_with("commande qui écrit"));
    found.extend(session.problems(&rapports, true).await);
    assert!(found.is_empty(), "{}", found.join("\n"));
    let (_, cards) = session.tool("read", json!({ "path": desk.root.join("Ailleurs/lu.txt") })).await;
    assert_eq!(cards.len(), 1, "un dossier non donné garde sa carte : {cards:?}");
}

/// « Accord à chaque action » : une commande qui écrit demande. Hors des dossiers, « Libre dans ses dossiers » demande aussi.
async fn still_asks(provider: &'static str) {
    let desk = Desk::new(provider).await;
    desk.agent("range", desk.granted());
    let project = desk.root.join("projet");
    let strict = desk.open("range", "c-strict", "strict", &project, None).await;
    let (tool, input) = strict.shell("echo x > neuf.txt");
    let (_, cards) = strict.tool(tool, input).await;
    assert_eq!(cards.len(), 1, "accord à chaque action : {cards:?}");
    let ask = desk.open("range", "c-ask", "ask", &project, None).await;
    let outside = desk.root.join("Ailleurs");
    let (tool, input) = ask.act("write", &outside.join("outil.txt"));
    let (reply, cards) = ask.tool(tool, input).await;
    assert!(provider == "codex" || cards.len() == 1, "hors des dossiers : {cards:?} {reply}");
    let shown = outside.display();
    // OpenCode ne contrôle que `cd` et le dossier de départ d’une commande ; Codex laisse son bac à sable refuser.
    let commands = match provider {
        "opencode" => vec![format!("cd '{shown}' && echo x > a.txt")],
        _ => vec![format!("echo x > '{shown}/a.txt'"), format!("python3 -c \"open('{shown}/b.txt','w')\"")],
    };
    for command in commands {
        let (tool, input) = ask.shell(&command);
        let (reply, cards) = ask.tool(tool, input).await;
        assert!(!cards.is_empty() || provider == "codex", "{command} : {reply}");
    }
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 2, "rien n’est écrit hors des dossiers");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai opencode du poste"]
async fn opencode_still_asks_outside_and_in_strict() {
    still_asks("opencode").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai claude du poste"]
async fn claude_still_asks_outside_and_in_strict() {
    still_asks("claude").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai codex du poste"]
async fn codex_still_asks_outside_and_in_strict() {
    still_asks("codex").await;
}
