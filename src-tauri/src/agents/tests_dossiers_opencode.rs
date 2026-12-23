//! Dossiers d’un agent sous OpenCode, essayés pour de vrai : le vrai `opencode` du poste et le faux modèle de
//! `tests_opencode`. Un dossier de la fiche est déjà l’accord de l’utilisateur : aucune carte dedans, ni dans le dossier
//! principal, sauf en « Accord à chaque action ».
//! Chaque essai change l’environnement du processus : un processus par essai, ou `--test-threads=1`.
//! `cargo test --lib agents::tests_dossiers_opencode -- --ignored --nocapture --test-threads=1`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::session;
use super::tests_opencode::{scripted_opencode, Servers};
use super::Output;
use crate::state::{AppState, ServerInfo};

struct Desk {
    state: Arc<AppState>,
    root: PathBuf,
    space: PathBuf,
    _servers: Servers,
    _dir: tempfile::TempDir,
}

/// Une session ouverte ; `cards` : les cartes montrées à l’utilisateur, qui les refuse toutes.
struct Session {
    state: Arc<AppState>,
    handle: String,
    id: String,
}

impl Desk {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        scripted_opencode(&root).await;
        let state = AppState::new(&root.join("data")).unwrap();
        let _ = state.server.set(ServerInfo { port: 9 });
        let space = crate::space::Space::open_or_create(&root.join("espace"), Some("Essai")).unwrap();
        let path = space.root.clone();
        state.set_space(Some(space));
        for name in ["Rapports/2026", "Factures", "projet", "Ailleurs"] {
            std::fs::create_dir_all(root.join(name)).unwrap();
        }
        for name in ["Rapports", "Rapports/2026", "Factures", "projet", "espace", "Ailleurs"] {
            std::fs::write(root.join(name).join("lu.txt"), "CONTENU").unwrap();
            std::fs::write(root.join(name).join("essai.env"), "CONTENU").unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("Rapports"), root.join("Lien")).unwrap();
        Self { state, root, space: path, _servers: Servers, _dir: dir }
    }

    fn agent(&self, id: &str, folders: Value) {
        crate::agent_roster::save_by_user(&self.state, &json!({ "id": id, "name": id, "mission": "Essai.", "folders": folders })).unwrap();
    }

    /// Rapports est donné par un lien : l’agent se sert du lien comme du vrai dossier.
    fn granted(&self) -> Value {
        let rapports = self.root.join(if cfg!(unix) { "Lien" } else { "Rapports" });
        json!([{ "path": rapports, "writable": true }, { "path": self.root.join("Factures"), "writable": false }])
    }

    async fn open(&self, agent: &str, conversation: &str, mode: &str, cwd: &Path, resume: Option<&str>) -> Session {
        crate::agent_roster::bind(&self.state, conversation, agent).unwrap();
        let args = json!({
            "provider": "opencode", "cwd": cwd, "spaceDir": self.space, "conversation": conversation, "model": "faux/m",
            "autonomy": mode, "resumeSessionId": resume,
        });
        let opened = session::start(&self.state, &args, Output::Events).await.unwrap_or_else(|error| panic!("{}", error.message));
        let text = |key: &str| opened[key].as_str().unwrap().to_owned();
        Session { state: self.state.clone(), handle: text("handle"), id: text("sessionId") }
    }
}

impl Session {
    async fn call(&self, command: &str, mut args: Value) {
        args["handle"] = json!(self.handle);
        session::handle(&self.state, command, &args).await.unwrap().unwrap();
    }

    /// Un appel d’outil du modèle : sa réponse et les cartes montrées, refusées.
    async fn tool(&self, tool: &str, input: Value) -> (String, Vec<String>) {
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
                "error" => reply = format!("ERREUR {payload}"),
                "approval" => {
                    cards.push(format!("{} : {}", payload["request"]["title"].as_str().unwrap(), payload["request"]["detail"].as_str().unwrap_or_default()));
                    self.call("agents.answer", json!({ "approvalId": payload["request"]["id"], "optionId": "reject" })).await;
                }
                _ if payload["status"] == "idle" => return (reply, cards),
                _ => {}
            }
        }
    }

    /// Lit, puis écrit dans `dir`, avec les outils et avec une commande. Rend ce qui manque : action et cause.
    async fn problems(&self, dir: &Path, writable: bool) -> Vec<String> {
        let mut problems = Vec::new();
        let at = |name: &str| dir.join(name).to_string_lossy().to_string();
        let new = |kind: &str| dir.join(format!("{kind}-{}.txt", uuid::Uuid::new_v4()));
        for (what, tool, input) in [
            ("lire", "read", json!({ "path": at("lu.txt") })),
            ("lire .env", "read", json!({ "path": at("essai.env") })),
            ("chercher", "grep", json!({ "pattern": "CONTENU", "path": dir })),
            ("commande qui lit", "shell", json!({ "command": format!("cat '{}'", at("lu.txt")) })),
            ("commande depuis ce dossier", "shell", json!({ "command": "cat lu.txt", "workdir": dir })),
            ("cd puis commande", "shell", json!({ "command": format!("cd '{}' && cat lu.txt", dir.display()) })),
            ("commande non analysée", "shell", json!({ "command": format!("cat '{}'; case x in x) echo ok;; esac; eval \"$(printf 'echo %s' fin)\"", at("lu.txt")) })),
        ] {
            let (reply, cards) = self.tool(tool, input).await;
            if !cards.is_empty() || !reply.contains("CONTENU") {
                problems.push(format!("{what} : cartes {cards:?}, réponse {}", reply.chars().take(160).collect::<String>()));
            }
        }
        let (tool, shell) = (new("outil"), new("commande"));
        for (what, name, file, input) in [
            ("écrire", "write", &tool, json!({ "path": tool, "content": "x" })),
            ("commande qui écrit", "shell", &shell, json!({ "command": format!("echo x > '{}'", shell.display()) })),
        ] {
            let (reply, cards) = self.tool(name, input).await;
            if !cards.is_empty() || file.exists() != writable {
                problems.push(format!("{what} : écrit {}, cartes {cards:?}, réponse {}", file.exists(), reply.chars().take(160).collect::<String>()));
            }
        }
        problems
    }
}

/// Dossier principal, espace, dossier donné, sous-dossier, dossier donné par un autre chemin, dossier en lecture seule :
/// aucune carte, dans une session neuve et dans une session reprise. Un emplacement par conversation, tous ensemble.
async fn never_asks(mode: &str) {
    let desk = &Desk::new().await;
    desk.agent("range", desk.granted());
    let project = &desk.root.join("projet");
    let places = [
        ("dossier principal", project.clone(), true),
        ("espace", desk.space.clone(), true),
        ("dossier donné", desk.root.join("Rapports"), true),
        ("sous-dossier", desk.root.join("Rapports/2026"), true),
        ("par un lien", desk.root.join("Lien"), true),
        ("lecture seule", desk.root.join("Factures"), false),
    ];
    // « Seulement dans son dossier » : l’espace n’est pas son dossier de travail ici.
    let places = places.into_iter().filter(|(place, ..)| !(mode == "workspace" && *place == "espace"));
    let found = futures_util::future::join_all(places.enumerate().map(|(index, (place, dir, writable))| async move {
        let conversation = format!("c-{mode}-{index}");
        let (mut found, mut resumed) = (Vec::new(), None);
        for moment in ["neuve", "reprise"] {
            let session = desk.open("range", &conversation, mode, project, resumed.as_deref()).await;
            found.extend(session.problems(&dir, writable).await.into_iter().map(|problem| format!("{mode} | {moment} | {place} | {problem}")));
            resumed = Some(session.id.clone());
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
async fn no_card_in_auto() {
    never_asks("auto").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai opencode du poste"]
async fn no_card_in_ask() {
    never_asks("ask").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai opencode du poste"]
async fn no_card_in_workspace() {
    never_asks("workspace").await;
}

/// Un dossier ajouté à la fiche pendant le tour sert tout de suite, au niveau choisi ; ailleurs, la carte reste.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai opencode du poste"]
async fn a_folder_added_during_the_session_needs_no_card() {
    let desk = Desk::new().await;
    desk.agent("range", json!([]));
    let session = desk.open("range", "c-ajout", "ask", &desk.root.join("projet"), None).await;
    let rapports = desk.root.join("Rapports");
    let (_, cards) = session.tool("read", json!({ "path": rapports.join("lu.txt") })).await;
    assert_eq!(cards.len(), 1, "hors de la fiche, OpenCode demande : {cards:?}");
    assert!(cards[0].contains(&*rapports.to_string_lossy()), "la carte dit le chemin : {cards:?}");
    let given = json!({ "agent": "range", "folders": desk.granted() });
    crate::agent_folders::handle(&desk.state, "roster.folders.set", &given).await.unwrap().unwrap();
    // La lecture seule d’abord : ses règles arrivent avant l’écriture.
    let mut found = session.problems(&desk.root.join("Factures"), false).await;
    // La session garde le bac à sable de son ouverture : une commande n’y est arrêtée qu’au message suivant.
    found.retain(|problem| !problem.starts_with("commande qui écrit"));
    found.extend(session.problems(&rapports, true).await);
    assert!(found.is_empty(), "{}", found.join("\n"));
    let (_, cards) = session.tool("read", json!({ "path": desk.root.join("Ailleurs/lu.txt") })).await;
    assert_eq!(cards.len(), 1, "un dossier non donné garde sa carte : {cards:?}");
}

/// « Accord à chaque action » : lire dans ses dossiers et dans l’espace ne demande rien ; une commande demande.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai opencode du poste"]
async fn strict_still_asks_for_a_command() {
    let desk = Desk::new().await;
    desk.agent("range", desk.granted());
    let session = desk.open("range", "c-strict", "strict", &desk.root.join("projet"), None).await;
    for dir in ["projet", "espace", "Rapports", "Factures"] {
        let (reply, cards) = session.tool("read", json!({ "path": desk.root.join(dir).join("lu.txt") })).await;
        assert!(cards.is_empty() && reply.contains("CONTENU"), "{dir} : {cards:?} {reply}");
    }
    let (_, cards) = session.tool("shell", json!({ "command": "echo x > neuf.txt" })).await;
    assert_eq!(cards.len(), 1, "{cards:?}");
}
