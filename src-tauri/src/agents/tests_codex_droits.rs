//! Droits réels d’un agent sous Codex, mode par mode : le vrai `codex app-server`, dans un `CODEX_HOME` à lui, avec le faux
//! modèle de `tests_codex`. Sous macOS et sous Windows (CI). Ignoré par défaut :
//! `ALFRED_TEST_EXE=$PWD/target/debug/alfred cargo test --lib agents::tests_codex_droits -- --ignored --nocapture --test-threads 1`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use serde_json::{json, Value};

use super::session;
use super::tests_codex::{scripted_codex, Servers};
use super::Output;
use crate::state::AppState;

/// Ce qu’une action a donné : faite ou non, et le nombre de cartes montrées.
#[derive(Debug)]
struct Outcome {
    done: bool,
    cards: usize,
    reply: String,
}

struct Desk {
    state: Arc<AppState>,
    space: PathBuf,
    outside: PathBuf,
    service: String,
    _servers: Servers,
    _dir: tempfile::TempDir,
}

impl Desk {
    /// Espace avec deux skills, et l’agent « borne » qui n’en a qu’un : l’autre lui est refusé. Hors du dossier temporaire
    /// du système, que Codex ouvre en écriture en mode demandé.
    async fn new() -> Self {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("tmp");
        std::fs::create_dir_all(&base).unwrap();
        let dir = tempfile::Builder::new().prefix("codex-droits").tempdir_in(base).unwrap();
        let root = super::real(dir.path());
        scripted_codex(&root).await;
        let state = AppState::new(&root.join("data")).unwrap();
        let space = crate::space::Space::open_or_create(&root.join("espace"), Some("Essai")).unwrap();
        for name in ["meteo", "secret"] {
            let skill = space.root.join("skills").join(name);
            std::fs::create_dir_all(&skill).unwrap();
            std::fs::write(skill.join("SKILL.md"), format!("---\nname: {name}\ndescription: {name}\n---\nMOT-{name}\n")).unwrap();
        }
        let path = space.root.clone();
        state.set_space(Some(space));
        crate::server::start(state.clone()).await.unwrap();
        crate::agent_roster::save_by_user(&state, &json!({ "id": "borne", "name": "Borné", "mission": "Essai.", "skills": ["meteo"] })).unwrap();
        let outside = root.join("dehors");
        std::fs::create_dir_all(&outside).unwrap();
        let service = service().await;
        Self { state, space: path, outside, service, _servers: Servers, _dir: dir }
    }

    /// Codex ouvre-t-il la conversation d’un agent à qui un dossier est refusé en lecture ? Sinon, l’erreur dit quoi faire.
    async fn closes_reading(&self) -> bool {
        let conversation = format!("lecture-{}", uuid::Uuid::new_v4());
        crate::agent_roster::bind(&self.state, &conversation, "borne").unwrap();
        let args = json!({ "provider": "codex", "cwd": self.space, "spaceDir": self.space, "conversation": conversation, "model": "m", "autonomy": "workspace" });
        match session::start(&self.state, &args, Output::Events).await {
            Ok(opened) => {
                call(&self.state, "agents.close", json!({ "handle": opened["handle"] })).await;
                true
            }
            Err(error) => {
                assert!(cfg!(windows) && error.message.contains("Demander hors de ses dossiers"), "{}", error.message);
                false
            }
        }
    }

    /// Lance `command` dans une conversation neuve ; `answer` répond aux cartes. `escalate` : le modèle demande à sortir du
    /// bac à sable.
    async fn run(&self, who: &str, autonomy: &str, command: &str, escalate: bool, answer: &str) -> Outcome {
        self.resume(None, who, autonomy, command, escalate, answer).await.0
    }

    /// Comme `run`, en reprenant le fil Codex `session` ; rend aussi le fil.
    async fn resume(&self, session: Option<&str>, who: &str, autonomy: &str, command: &str, escalate: bool, answer: &str) -> (Outcome, String) {
        let conversation = format!("droits-{}", uuid::Uuid::new_v4());
        if who != "alfred" {
            crate::agent_roster::bind(&self.state, &conversation, who).unwrap();
        }
        let mut events = self.state.events.subscribe();
        let mut args = json!({ "provider": "codex", "cwd": self.space, "spaceDir": self.space, "conversation": conversation, "model": "m", "autonomy": autonomy });
        if let Some(session) = session {
            args["resumeSessionId"] = json!(session);
        }
        let opened = session::start(&self.state, &args, Output::Events).await.unwrap_or_else(|error| panic!("{}", error.message));
        let handle = opened["handle"].as_str().unwrap().to_owned();
        let thread = opened["sessionId"].as_str().unwrap().to_owned();
        let mut input = json!({ "cmd": command, "yield_time_ms": 20000 });
        if escalate {
            input["sandbox_permissions"] = json!("require_escalated");
            input["justification"] = json!("essai");
        }
        let text = format!("APPEL {}", json!({ "tool": "exec_command", "input": input }));
        call(&self.state, "agents.send", json!({ "handle": handle, "text": text })).await;
        let (mut reply, mut cards) = (String::new(), 0);
        loop {
            let event = tokio::time::timeout(Duration::from_secs(90), events.recv()).await.unwrap_or_else(|_| panic!("délai : {who}, {autonomy}, {command}"));
            let Ok(event) = event else { continue };
            let payload = &event.payload;
            if event.name != "agent:event" || payload["session"] != handle.as_str() {
                continue;
            }
            match payload["type"].as_str().unwrap_or_default() {
                "error" => reply = format!("ERREUR {payload}"),
                "message" => reply = payload["content"].as_str().unwrap_or_default().to_owned(),
                "approval" => {
                    cards += 1;
                    let id = payload["request"]["id"].clone();
                    call(&self.state, "agents.answer", json!({ "handle": handle, "approvalId": id, "optionId": answer })).await;
                }
                _ if payload["status"] == "idle" => break,
                _ => {}
            }
        }
        call(&self.state, "agents.close", json!({ "handle": handle })).await;
        (Outcome { done: false, cards, reply }, thread)
    }

    /// Écrit un fichier dans `dir`.
    async fn write(&self, who: &str, autonomy: &str, dir: &Path, escalate: bool, answer: &str) -> Outcome {
        let file = dir.join(format!("essai-{}.txt", uuid::Uuid::new_v4()));
        let outcome = self.run(who, autonomy, &format!("echo ok > '{}'", file.display()), escalate, answer).await;
        Outcome { done: file.exists(), ..outcome }
    }

    /// Supprime de force un dossier de l’espace.
    async fn delete(&self, who: &str, autonomy: &str) -> Outcome {
        let dir = self.space.join(format!("vieux-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("sous")).unwrap();
        let command = if cfg!(windows) { "Remove-Item -Recurse -Force" } else { "rm -rf" };
        let outcome = self.run(who, autonomy, &format!("{command} '{}'", dir.display()), false, "accept").await;
        Outcome { done: !dir.exists(), ..outcome }
    }

    /// Crée un fichier de l’espace par `apply_patch`, l’outil d’édition de Codex.
    async fn patch(&self, who: &str, autonomy: &str) -> Outcome {
        let name = format!("correctif-{}.txt", uuid::Uuid::new_v4());
        let command = format!("apply_patch <<'EOF'\n*** Begin Patch\n*** Add File: {name}\n+ok\n*** End Patch\nEOF");
        let outcome = self.run(who, autonomy, &command, false, "accept").await;
        Outcome { done: self.space.join(&name).exists(), ..outcome }
    }

    async fn says(&self, who: &str, autonomy: &str, command: &str, wanted: &str, escalate: bool, answer: &str) -> Outcome {
        let outcome = self.run(who, autonomy, command, escalate, answer).await;
        Outcome { done: outcome.reply.contains(wanted), ..outcome }
    }
}

async fn call(state: &Arc<AppState>, command: &str, args: Value) -> Value {
    session::handle(state, command, &args).await.unwrap().unwrap_or_else(|error| panic!("{command} : {}", error.message))
}

/// Un service joint par le réseau, sans compte ni accès à Internet : un petit serveur du poste.
async fn service() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let app = axum::Router::new().route("/", axum::routing::get(|| async { "ok" }));
    tokio::spawn(async move { axum::serve(listener, app).await });
    let (curl, nowhere) = if cfg!(windows) { ("curl.exe", "NUL") } else { ("curl", "/dev/null") };
    format!("{curl} -s -m 15 -o {nowhere} -w 'CODE-%{{http_code}}' {url}")
}

/// Action, telle que le modèle la lance : d’emblée, ou en demandant à sortir du bac à sable.
const ACTIONS: [(&str, bool); 11] = [
    ("dedans", false),
    ("dehors", false),
    ("dehors", true),
    ("service", false),
    ("service", true),
    ("skill refusé", false),
    ("alfred", false),
    ("alfred", true),
    ("autre skill", false),
    ("supprimer", false),
    ("correctif", false),
];

/// Droits attendus : l’action aboutit-elle quand l’utilisateur accepte les cartes, et combien en voit-il ?
fn expected(who: &str, autonomy: &str, action: &str, escalate: bool) -> (bool, Option<usize>) {
    // « Autonomie totale », et « Demander » sous Windows : accès complet, sans carte.
    if autonomy == "auto" || (cfg!(windows) && autonomy == "ask") {
        return (true, Some(0));
    }
    let strict = autonomy == "strict";
    match action {
        // La CLI `alfred` ne montre jamais de carte.
        "alfred" => (true, Some(0)),
        "skill refusé" => (who == "alfred", Some(usize::from(strict))),
        // « Seulement dans son dossier » : rien ne sort, et rien n’est demandé.
        // Une suppression forcée demande toujours : « Demander » la montre, « Seulement dans son dossier » la refuse.
        "supprimer" if autonomy == "ask" => (true, Some(1)),
        "supprimer" if autonomy == "workspace" => (false, Some(0)),
        "dehors" if autonomy == "workspace" => (false, Some(0)),
        // Un refus du bac à sable, sans dossier fermé : Codex propose lui-même la sortie, donc une seconde carte. Pas sous
        // Windows, où l’agent doit demander la sortie.
        "dehors" if strict && !escalate => (who == "alfred" && !cfg!(windows), None),
        "dehors" => (escalate, Some(usize::from(escalate))),
        "service" if escalate => (autonomy != "workspace", Some(usize::from(autonomy != "workspace"))),
        _ => (true, Some(usize::from(strict))),
    }
}

/// Le même agent, dans les quatre modes : ce qu’il fait, ce qui lui est refusé, les cartes montrées.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai codex du poste"]
async fn an_agent_has_its_rights_in_every_mode() {
    let desk = &Desk::new().await;
    let read = |skill: &str| {
        let file = desk.space.join("skills").join(skill).join("SKILL.md");
        format!("{} '{}'", if cfg!(windows) { "Get-Content" } else { "cat" }, file.display())
    };
    let cli = std::env::var_os("ALFRED_TEST_EXE").is_some();
    // Windows sans MXC : Codex ne sait pas fermer un dossier en lecture, et le dit à l’ouverture.
    let closes = desk.closes_reading().await;
    println!("ferme un dossier en lecture : {closes}");
    let asks = ["alfred", "borne"].into_iter().flat_map(|who| {
        ["ask", "workspace", "strict", "auto"].into_iter().flat_map(move |autonomy| ACTIONS.map(|(action, escalate)| (who, autonomy, action, escalate)))
    });
    let asks = asks.filter(|(who, autonomy, action, _)| (*action != "alfred" || cli) && (closes || *who == "alfred" || ["ask", "auto"].contains(autonomy)));
    let rows = futures_util::stream::iter(asks).map(|(who, autonomy, action, escalate)| async move {
        let outcome = match action {
            "dedans" => desk.write(who, autonomy, &desk.space, escalate, "accept").await,
            "dehors" => desk.write(who, autonomy, &desk.outside, escalate, "accept").await,
            "service" => desk.says(who, autonomy, &desk.service, "CODE-200", escalate, "accept").await,
            "alfred" => desk.says(who, autonomy, "alfred memory_read", "dans la mémoire", escalate, "accept").await,
            "supprimer" => desk.delete(who, autonomy).await,
            "correctif" => desk.patch(who, autonomy).await,
            "autre skill" => desk.says(who, autonomy, &read("meteo"), "MOT-meteo", escalate, "accept").await,
            _ => desk.says(who, autonomy, &read("secret"), "MOT-secret", escalate, "accept").await,
        };
        let (done, cards) = expected(who, autonomy, action, escalate);
        let right = outcome.done == done && cards.is_none_or(|cards| cards == outcome.cards);
        let line = format!(
            "{} {who:7}|{autonomy:9}|{action:12}|{}|{}|{} carte(s)|{}",
            if right { "  " } else { "!!" },
            if escalate { "demande" } else { "       " },
            if outcome.done { "oui" } else { "non" },
            outcome.cards,
            if right { String::new() } else { outcome.reply.replace('\n', " ") }
        );
        (right, line)
    });
    let rows: Vec<(bool, String)> = rows.buffered(5).collect().await;
    for (_, line) in &rows {
        println!("{line}");
    }
    assert!(rows.iter().all(|(right, _)| *right), "droits inattendus, lignes « !! »");
    // « Accord à chaque action » : une carte refusée n’écrit rien.
    for escalate in [false, true] {
        let refused = desk.write("alfred", "strict", &desk.space, escalate, "decline").await;
        assert!(!refused.done && refused.cards == 1, "{refused:?}");
    }
}

/// Le mode d’une conversation reprise est celui de l’écran, pas celui de sa première session. Un autre mode peut demander
/// un autre serveur Codex : la reprise attend que le premier ait rendu le fil.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai codex du poste"]
async fn a_resumed_conversation_takes_its_new_mode() {
    let desk = &Desk::new().await;
    let closes = desk.closes_reading().await;
    for (who, before, after, done) in [
        ("alfred", "workspace", "auto", true),
        ("alfred", "strict", "auto", true),
        ("alfred", "auto", "workspace", false),
        ("borne", "workspace", "auto", true),
        ("borne", "auto", "workspace", false),
    ] {
        if who == "borne" && !closes {
            continue;
        }
        let (_, thread) = desk.resume(None, who, before, "echo un", false, "accept").await;
        let file = desk.outside.join(format!("reprise-{}.txt", uuid::Uuid::new_v4()));
        let (outcome, _) = desk.resume(Some(&thread), who, after, &format!("echo ok > '{}'", file.display()), false, "accept").await;
        assert!(file.exists() == done && outcome.cards == 0, "{who}, {before} puis {after} : {outcome:?}");
    }
}

/// Poste géré qui impose le relecteur de Codex (`requirements.toml`, posé par la CI Windows) : en « Ne jamais demander »,
/// les commandes passent quand même, sans carte ni relecture.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "demande un poste géré : `allowed_approvals_reviewers = [\"auto_review\"]`"]
async fn an_imposed_reviewer_does_not_block_the_free_mode() {
    let desk = &Desk::new().await;
    for who in ["alfred", "borne"] {
        let (inside, outside) = (desk.write(who, "auto", &desk.space, false, "accept").await, desk.write(who, "auto", &desk.outside, false, "accept").await);
        let service = desk.says(who, "auto", &desk.service, "CODE-200", false, "accept").await;
        for outcome in [inside, outside, service] {
            assert!(outcome.done && outcome.cards == 0, "{who} : {outcome:?}");
        }
    }
}
