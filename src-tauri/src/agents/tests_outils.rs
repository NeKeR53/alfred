//! Outils et serveurs MCP retirés par la fiche (AP-102), avec les vrais harnais du poste : un faux modèle note les outils
//! qu’il reçoit, sans compte ni réseau. Même résultat dans un fil, une tâche confiée et un passage d’automatisation. Chaque
//! essai change l’environnement du processus : un par processus.
//! `cargo test --lib agents::tests_outils::claude -- --ignored --nocapture --exact`.

use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{json, Value};

use super::session;
use super::Output;
use crate::kernel::state::{AppState, ServerInfo};

/// Demandes reçues par le faux modèle.
static ASKED: Mutex<Vec<Value>> = Mutex::new(Vec::new());

/// Note la demande et la refuse : la liste des outils suffit.
async fn model(axum::Json(body): axum::Json<Value>) -> (axum::http::StatusCode, axum::Json<Value>) {
    ASKED.lock().unwrap().push(body);
    (axum::http::StatusCode::BAD_REQUEST, axum::Json(json!({ "type": "error", "error": { "type": "invalid_request_error", "message": "essai" } })))
}

/// Serveur MCP d’essai : un seul outil, `outil_<nom>`.
const MCP: &str = r#"import json, sys
name = sys.argv[1]
for line in sys.stdin:
    asked = json.loads(line)
    if "id" not in asked:
        continue
    method, reply = asked["method"], {}
    if method == "initialize":
        reply = {"protocolVersion": asked["params"]["protocolVersion"], "capabilities": {"tools": {}}, "serverInfo": {"name": name, "version": "1"}}
    elif method == "tools/list":
        reply = {"tools": [{"name": "outil_" + name, "description": "Outil " + name, "inputSchema": {"type": "object", "properties": {}}}]}
    print(json.dumps({"jsonrpc": "2.0", "id": asked["id"], "result": reply}), flush=True)
"#;

/// Configure le harnais dans `root` : le faux modèle, et deux serveurs MCP, « essai » et « garde ».
pub(super) fn configure(provider: &str, root: &Path, url: &str) -> Value {
    let script = root.join("mcp.py");
    std::fs::write(&script, MCP).unwrap();
    let home = root.join("harnais");
    std::fs::create_dir_all(&home).unwrap();
    let servers = ["essai", "garde"];
    match provider {
        "claude" => {
            let servers: serde_json::Map<String, Value> = servers.map(|name| (name.to_string(), json!({ "command": "python3", "args": [script, name] }))).into_iter().collect();
            std::fs::write(home.join(".claude.json"), json!({ "mcpServers": servers, "hasCompletedOnboarding": true }).to_string()).unwrap();
            std::env::set_var("CLAUDE_CONFIG_DIR", &home);
            std::env::set_var("ANTHROPIC_BASE_URL", url);
            std::env::set_var("ANTHROPIC_API_KEY", "essai");
            json!({ "model": "sonnet" })
        }
        "codex" => {
            let servers = servers.map(|name| format!("[mcp_servers.{name}]\ncommand = \"python3\"\nargs = [{}, \"{name}\"]\n", json!(script))).concat();
            let config = format!("model = \"m\"\nmodel_provider = \"faux\"\n\n[model_providers.faux]\nname = \"Faux\"\nbase_url = \"{url}/v1\"\nwire_api = \"responses\"\n\n{servers}");
            std::fs::write(home.join("config.toml"), config).unwrap();
            std::env::set_var("CODEX_HOME", &home);
            json!({ "model": "m" })
        }
        _ => {
            for name in ["XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_STATE_HOME", "XDG_CACHE_HOME"] {
                std::env::set_var(name, home.join(name));
            }
            let servers: serde_json::Map<String, Value> = servers.map(|name| (name.to_string(), json!({ "type": "local", "command": ["python3", script, name] }))).into_iter().collect();
            let faux = json!({
                "npm": "@ai-sdk/openai-compatible", "name": "Faux", "options": { "baseURL": format!("{url}/v1"), "apiKey": "x" },
                "models": { "m": { "name": "m", "limit": { "context": 100_000, "output": 4000 } } },
            });
            std::env::set_var("OPENCODE_CONFIG_CONTENT", json!({ "provider": { "faux": faux }, "mcp": servers }).to_string());
            json!({ "model": "faux/m" })
        }
    }
}

/// Ce que le modèle voit : recherche web, sous-agents, serveur « essai ». `None` : le serveur « garde », jamais retiré, n’est
/// pas encore chargé.
fn seen(body: &Value) -> Option<[bool; 3]> {
    // Claude Code et Codex donnent chaque outil ; OpenCode nomme les serveurs dans le catalogue de `execute` (« - garde »).
    let (tools, catalog) = (body["tools"].to_string(), body["messages"].to_string());
    let server = |name: &str| tools.contains(&format!("outil_{name}")) || catalog.contains(&format!("\\n- {name}\\n"));
    let named = |names: &[&str]| {
        body["tools"].as_array().into_iter().flatten().any(|tool| {
            let known = [&tool["name"], &tool["function"]["name"], &tool["type"]];
            let inner = tool["tools"].as_array().into_iter().flatten().map(|tool| &tool["name"]);
            known.into_iter().chain(inner).filter_map(Value::as_str).any(|name| names.contains(&name))
        })
    };
    server("garde").then(|| {
        [named(&["WebSearch", "WebFetch", "web_search", "webfetch", "websearch"]), named(&["Task", "Agent", "spawn_agent", "subagent", "task"]), server("essai")]
    })
}

async fn tools_of_a_card(provider: &str) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let app = axum::Router::new().fallback(axum::routing::post(model));
    tokio::spawn(async move { axum::serve(listener, app).await });
    let dir = tempfile::tempdir().unwrap();
    let root = super::real(dir.path());
    let extra = configure(provider, &root, &url);
    let state = AppState::new(&root.join("data")).unwrap();
    let _ = state.server.set(ServerInfo { port: 9 });
    let space = crate::kernel::space::Space::open_or_create(&root.join("espace"), Some("Essai")).unwrap();
    let cwd = space.root.clone();
    state.set_space(Some(space));
    let started = std::time::Instant::now();
    let servers = session::handle(&state, "agents.servers", &json!({ "provider": provider, "cwd": cwd })).await.unwrap().unwrap_or_else(|error| panic!("{}", error.message));
    println!("## {provider} : serveurs {servers} en {} ms", started.elapsed().as_millis());
    assert_eq!(servers, json!(["essai", "garde"]));

    // « absent » n’existe pas dans ce harnais : il ne gêne rien.
    let cards = [json!({ "id": "entier", "name": "Entier", "mission": "Essai." }), json!({ "id": "reduit", "name": "Réduit", "mission": "Essai.", "removedTools": ["web", "subagents"], "removedServers": ["essai", "absent"] })];
    for card in &cards {
        crate::agents::agent_roster::save_by_user(&state, card).unwrap();
    }
    let mut wrong = Vec::new();
    for (agent, given) in [("entier", true), ("reduit", false)] {
        for place in ["fil", "tache", "passage"] {
            let conversation = format!("{agent}-{place}");
            if place == "fil" {
                crate::agents::agent_roster::bind(&state, &conversation, agent).unwrap();
            } else {
                crate::agents::agent_roster::bind_delegate(&state, &conversation, agent).unwrap();
            }
            if place == "passage" {
                let scope = crate::kernel::app_db::AgentScope { module: "automatisation:essai".into(), ..Default::default() };
                crate::kernel::app_db::set_agent_scope(&state.app_db.lock().unwrap(), &conversation, &scope).unwrap();
            }
            let mut args = json!({ "provider": provider, "cwd": cwd, "spaceDir": cwd, "conversation": conversation, "autonomy": "ask" });
            for (key, value) in extra.as_object().unwrap() {
                args[key] = value.clone();
            }
            let handle = session::start(&state, &args, Output::Events).await.unwrap_or_else(|error| panic!("{conversation} : {}", error.message))["handle"].clone();
            // Un serveur MCP se charge après l’ouverture : la demande repart tant que « garde » manque.
            let mut found = None;
            for _ in 0..4 {
                let before = ASKED.lock().unwrap().len();
                let _ = session::handle(&state, "agents.send", &json!({ "handle": handle, "text": "Bonjour" })).await;
                tokio::time::sleep(Duration::from_millis(1500)).await;
                found = ASKED.lock().unwrap()[before..].iter().find_map(seen);
                if found.is_some() {
                    break;
                }
            }
            println!("## {provider} {conversation} : [web, sous-agents, essai] = {found:?}");
            if found != Some([given; 3]) {
                wrong.push(conversation);
            }
            let _ = session::handle(&state, "agents.close", &json!({ "handle": handle })).await;
        }
    }
    super::shutdown();
    if !wrong.is_empty() {
        println!("## demandes : {}", json!(*ASKED.lock().unwrap()));
    }
    assert!(wrong.is_empty(), "{provider} : {wrong:?}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai claude du poste"]
async fn claude() {
    tools_of_a_card("claude").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai codex du poste"]
async fn codex() {
    tools_of_a_card("codex").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai opencode du poste"]
async fn opencode() {
    tools_of_a_card("opencode").await;
}
