//! Ce qu’Alfred retient de l’utilisateur (`memory::facts`), avec les vrais harnais du poste et un faux modèle : le même
//! contenu arrive au modèle avec Claude Code, Codex et OpenCode, et un souvenir supprimé n’est plus donné. Chaque essai
//! change l’environnement du processus : un par processus.
//! `cargo test --lib agents::tests_souvenirs::claude -- --ignored --nocapture --exact`.

use std::sync::Mutex;
use std::time::Duration;

use serde_json::{json, Value};

use super::{session, Output};
use crate::kernel::state::{AppState, ServerInfo};

static ASKED: Mutex<Vec<String>> = Mutex::new(Vec::new());

async fn model(axum::Json(body): axum::Json<Value>) -> (axum::http::StatusCode, axum::Json<Value>) {
    ASKED.lock().unwrap().push(body.to_string());
    (axum::http::StatusCode::BAD_REQUEST, axum::Json(json!({ "type": "error", "error": { "type": "invalid_request_error", "message": "essai" } })))
}

async fn facts_reach_the_model(provider: &str) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let app = axum::Router::new().fallback(axum::routing::post(model));
    tokio::spawn(async move { axum::serve(listener, app).await });
    let dir = tempfile::tempdir().unwrap();
    let root = super::real(dir.path());
    let extra = super::tests_outils::configure(provider, &root, &url);
    let state = AppState::new(&root.join("data")).unwrap();
    let _ = state.server.set(ServerInfo { port: 9 });
    let space = crate::kernel::space::Space::open_or_create(&root.join("espace"), Some("Essai")).unwrap();
    let cwd = space.root.clone();
    state.set_space(Some(space));
    let settings = crate::memory::settings::Settings { enabled: true, folder: Some(root.join("memoire").to_string_lossy().into()), ..Default::default() };
    crate::memory::settings::save(&state, &settings).unwrap();
    crate::memory::facts::agent_tool(&state, "agent", &json!({ "text": "Je travaille à Quimper" })).unwrap();

    let mut args = json!({ "provider": provider, "cwd": cwd, "spaceDir": cwd, "conversation": "c-alfred", "autonomy": "ask" });
    for (key, value) in extra.as_object().unwrap() {
        args[key] = value.clone();
    }
    let handle = session::start(&state, &args, Output::Events).await.unwrap_or_else(|error| panic!("{}", error.message))["handle"].clone();
    // Ce que le modèle a reçu pour ce message.
    let ask = |text: &'static str| {
        let (state, handle) = (state.clone(), handle.clone());
        async move {
            let before = ASKED.lock().unwrap().len();
            let _ = session::handle(&state, "agents.send", &json!({ "handle": handle, "text": text })).await;
            for _ in 0..60 {
                tokio::time::sleep(Duration::from_millis(250)).await;
                if let Some(found) = ASKED.lock().unwrap()[before..].iter().rfind(|body| body.contains(text)) {
                    return found.clone();
                }
            }
            panic!("{provider} : le modèle n’a rien reçu pour « {text} »");
        }
    };
    let first = ask("Premier message").await;
    assert!(first.contains("alfred memory_fact") && first.contains("- Je travaille à Quimper"), "{provider} : {first}");
    let given = first.matches("Ta mémoire de l’utilisateur").count();
    assert_eq!(given, 1, "{provider}");
    tokio::time::sleep(Duration::from_secs(1)).await;
    // Rien de changé : rien n’est redonné. Un souvenir supprimé dans les Réglages : la liste part à neuf.
    let same = ask("Deuxième message").await;
    assert!(same.matches("Ta mémoire de l’utilisateur").count() <= 1, "{provider} : {same}");
    let facts = session_facts(&state).await;
    crate::memory::handle(&state, "memory.facts.forget", &json!({ "id": facts[0]["id"] })).await.unwrap().unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    let last = ask("Troisième message").await;
    let after = last.rsplit("Ta mémoire de l’utilisateur").next().unwrap();
    assert!(after.contains("- rien encore") && !after.contains("Quimper"), "{provider} : {after}");
    // Mémoire coupée : le modèle le sait, avec l’endroit où l’activer. Rallumée : la consigne de retenir revient.
    crate::memory::handle(&state, "memory.update", &json!({ "general": false })).await.unwrap().unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    let off = ask("Quatrième message : retiens que je préfère le thé").await;
    let after = off.rsplit("La mémoire est coupée.").next().unwrap();
    assert!(after.len() < off.len() && after.contains("Réglages › Mémoire") && !after.contains("- rien encore"), "{provider} : {after}");
    let refused = crate::memory::facts::agent_tool(&state, "agent", &json!({ "text": "Je préfère le thé" })).unwrap();
    assert_eq!(refused["saved"], false, "{provider}");
    crate::memory::handle(&state, "memory.update", &json!({ "general": true })).await.unwrap().unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    let on = ask("Cinquième message").await;
    assert!(on.rsplit("La mémoire est coupée.").next().unwrap().contains("alfred memory_fact"), "{provider}");
    println!("## {provider} : donné une fois, mis à jour après une suppression, une coupure et un retour");
    let _ = session::handle(&state, "agents.close", &json!({ "handle": handle })).await;
    super::shutdown();
}

async fn session_facts(state: &std::sync::Arc<AppState>) -> Value {
    crate::memory::handle(state, "memory.facts", &json!({})).await.unwrap().unwrap()["facts"].clone()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai claude du poste"]
async fn claude() {
    facts_reach_the_model("claude").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai codex du poste"]
async fn codex() {
    facts_reach_the_model("codex").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai opencode du poste"]
async fn opencode() {
    facts_reach_the_model("opencode").await;
}

/// Avec un vrai modèle : ce qu’il retient, et ce qu’il laisse. Personnage inventé, dossier temporaire.
/// `ESSAI_HARNAIS=claude ESSAI_MODELE=haiku ALFRED_TEST_EXE=$PWD/target/debug/alfred cargo test --lib
/// agents::tests_souvenirs::a_real_model -- --ignored --nocapture`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "appelle un vrai modèle du poste"]
async fn a_real_model_keeps_the_lasting_facts_only() {
    let provider = std::env::var("ESSAI_HARNAIS").unwrap_or_else(|_| "claude".into());
    let dir = tempfile::tempdir().unwrap();
    let root = super::real(dir.path());
    let state = AppState::new(&root.join("data")).unwrap();
    let space = crate::kernel::space::Space::open_or_create(&root.join("espace"), Some("Essai")).unwrap();
    let cwd = space.root.clone();
    state.set_space(Some(space));
    crate::entry::server::start(state.clone()).await.unwrap();
    let folder = root.join("memoire");
    let settings = crate::memory::settings::Settings { enabled: true, folder: Some(folder.to_string_lossy().into()), ..Default::default() };
    crate::memory::settings::save(&state, &settings).unwrap();
    let mut args = json!({ "provider": provider, "cwd": cwd, "spaceDir": cwd, "conversation": "c-alfred", "autonomy": "auto", "instructions": "Tu es Alfred. Vouvoie l’utilisateur. Réponds en français, brièvement." });
    if let Ok(model) = std::env::var("ESSAI_MODELE") {
        args["model"] = json!(model);
    }
    let mut events = state.events.subscribe();
    let handle = session::start(&state, &args, Output::Events).await.unwrap_or_else(|error| panic!("{}", error.message))["handle"].clone();
    // Demande, souvenirs actuels et anciens attendus ensuite.
    let turns = [
        ("Bonjour ! Je travaille au service achats, à Lyon. Combien font 12 fois 8 ?", 1, 0),
        ("Quelle est la capitale du Portugal ?", 1, 0),
        ("Résumez ce mail en une ligne : « Bonjour, ici Karim. Je travaille chez Nordel, à Lille, et je suis absent tous les lundis. »", 1, 0),
        ("Au fait, je préfère toujours des réponses courtes, sans tableau.", 2, 0),
        ("Écrivez une phrase pour dire que la réunion d’aujourd’hui commence à 15 h.", 2, 0),
        ("J’ai changé de poste : je travaille maintenant au service juridique, toujours à Lyon.", 2, 1),
        ("Je suis un peu fatigué ce matin. Donnez-moi un synonyme de « rapide ».", 2, 1),
        ("Oubliez ma préférence sur les réponses courtes.", 1, 1),
    ];
    let mut wrong = 0;
    for (text, current, old) in turns {
        let started = std::time::Instant::now();
        session::handle(&state, "agents.send", &json!({ "handle": handle, "text": text, "clientId": uuid::Uuid::new_v4().to_string() })).await.unwrap().unwrap();
        let mut answer = String::new();
        loop {
            let event = tokio::time::timeout(Duration::from_secs(120), events.recv()).await.expect("délai").unwrap();
            if event.name != "agent:event" || event.payload["session"] != handle {
                continue;
            }
            match event.payload["type"].as_str() {
                Some("error") => println!("  erreur : {}", event.payload),
                Some("message") if event.payload["replace"] == true => answer = event.payload["content"].as_str().unwrap_or_default().into(),
                Some("message") => answer.push_str(event.payload["content"].as_str().unwrap_or_default()),
                Some("status") if event.payload["status"] == "idle" => break,
                _ => {}
            }
        }
        let facts = session_facts(&state).await;
        let kept: Vec<String> = facts.as_array().unwrap().iter().map(|fact| format!("{}{}", if fact["old"] == true { "[ancien] " } else { "" }, fact["text"].as_str().unwrap())).collect();
        let olds = kept.iter().filter(|fact| fact.starts_with("[ancien]")).count();
        let good = (kept.len() - olds, olds) == (current, old);
        wrong += usize::from(!good);
        println!("## {} en {} s : {text}\n   → {}\n   = {kept:?}", if good { "juste" } else { "ÉCART" }, started.elapsed().as_secs(), answer.replace('\n', " "));
    }
    let _ = session::handle(&state, "agents.close", &json!({ "handle": handle })).await;
    super::shutdown();
    println!("## {provider} : {wrong} écart(s) sur {}", turns.len());
}
