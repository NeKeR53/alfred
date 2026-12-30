//! Banc de mesure des appels d’outils d’un tour, avec les vrais CLI du poste, ignoré par défaut :
//! `MESURE_ESPACE=<copie d’un espace> MESURE_PROVIDER=claude MESURE_MESSAGE=<fichier> MESURE_INSTRUCTIONS=<fichier>
//! MESURE_SORTIE=<fichier.json> cargo test --lib agents::tests_mesure -- --ignored --nocapture`.
//! L’espace est ouvert comme dans Alfred (guides écrits, serveur local réel pour la CLI `alfred`) ; l’interface est
//! simulée : les captures rendent `MESURE_CAPTURE` (PNG en base64) ou un pixel blanc, les journaux de page sont vides, une
//! fonction échoue tout de suite (aucun compte relié). Codex : `MESURE_MODEL`, `MESURE_EFFORT`. Chaque activité du tour (outil,
//! commande, lecture) est écrite dans la sortie, une fois, avec son genre, son titre, son détail, son état et la taille lue.
//! `MESURE_AGENT=<id>` : la charte de cet agent, que `MESURE_FICHE` (JSON) crée, et le vrai Code Mode joué par Node.
//! `MESURE_AUTONOMIE` : `workspace` tient les commandes dans l’espace.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::session;
use super::Output;
use crate::kernel::state::AppState;

const BLANC: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8/x8AAwMCAO+ip1sAAAAASUVORK5CYII=";

/// Interface simulée : répond aux questions des outils de page comme une page sans erreur.
fn fausse_interface(state: &Arc<AppState>) {
    let mut events = state.events.subscribe();
    let state = state.clone();
    // Image de la capture : `MESURE_CAPTURE` (PNG en base64), sinon un pixel blanc.
    let capture = std::env::var("MESURE_CAPTURE").ok().and_then(|path| std::fs::read_to_string(path).ok()).unwrap_or_else(|| BLANC.into());
    tokio::spawn(async move {
        while let Ok(event) = events.recv().await {
            let Some(id) = event.payload["requestId"].as_str().map(str::to_string) else { continue };
            let page = event.payload["page"].clone();
            // Une fonction (tests de `check`) : sans compte relié dans une instance neuve, elle échoue tout de suite.
            // Code Mode (`alfred run`) tourne dans l’interface : sans elle, chaque exécution attendait 60 s.
            // `MESURE_AGENT` : Node le joue (`code_mode::testing::host`).
            if event.name == "agent:code" && std::env::var("MESURE_AGENT").is_ok() {
                continue;
            }
            if event.name == "function:call" || event.name == "agent:code" {
                let _ = state.resolve_ui(&id, Err("Aucun compte relié dans cette instance.".into()));
                continue;
            }
            let answer = match event.name.as_str() {
                "agent:frameErrors" | "agent:pageReview" => json!([]),
                // `MESURE_LOGS` (JSON) : la console de la page tant que `MESURE_LOGS_SI` (« fichier::texte ») est vrai,
                // comme après un clic de l’utilisateur sur un bouton cassé.
                "agent:pageLogs" => console_simulee(),
                "agent:pageSnapshot" => json!({
                    "page": page, "title": "Page", "displayed": false, "text": "heading 1 \"Page\"\ntable (3 lignes)", "truncated": false,
                }),
                "agent:pageScreenshot" => json!({
                    "page": page, "title": "Page", "displayed": true, "data": capture, "mimeType": "image/png",
                    "width": 1280, "height": 800, "clipped": false, "runtimeError": null,
                }),
                "agent:notify" => json!({ "system": false }),
                _ => continue,
            };
            let _ = state.resolve_ui(&id, Ok(answer));
        }
    });
}

fn console_simulee() -> Value {
    let (Ok(logs), Ok(condition)) = (std::env::var("MESURE_LOGS"), std::env::var("MESURE_LOGS_SI")) else { return json!([]) };
    let Some((fichier, texte)) = condition.split_once("::") else { return json!([]) };
    if !std::fs::read_to_string(fichier).is_ok_and(|contenu| contenu.contains(texte)) {
        return json!([]);
    }
    std::fs::read_to_string(logs).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_else(|| json!([]))
}

fn lu(var: &str) -> String {
    let path = std::env::var(var).unwrap_or_else(|_| panic!("{var} manque"));
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path} : {error}"))
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance un vrai CLI sur une copie d’espace, plusieurs minutes"]
async fn mesure_un_tour() {
    let espace = std::env::var("MESURE_ESPACE").expect("MESURE_ESPACE manque");
    let provider = std::env::var("MESURE_PROVIDER").unwrap_or_else(|_| "claude".into());
    let data = tempfile::tempdir().unwrap();
    let state = AppState::new(data.path()).unwrap();
    crate::entry::server::start(state.clone()).await.unwrap();
    crate::entry::dispatch::dispatch(state.clone(), "space.open", json!({ "path": espace, "name": "Essai", "existing": std::path::Path::new(&espace).join("alfred.json").is_file() })).await.unwrap();
    fausse_interface(&state);
    let mut events = state.events.subscribe();

    // `MESURE_AGENT` : la conversation est celle de cet agent. Sa charte vient du cœur, et `MESURE_FICHE` (JSON) la crée.
    let instructions = match std::env::var("MESURE_AGENT") {
        Ok(agent) => {
            crate::skills::code_mode::testing::host(&state);
            crate::testing::grant_creation(&state);
            crate::kernel::app_db::set_setting(&state.app_db.lock().unwrap(), crate::studio::creator_access::PROFILE_SETTING, &json!("creator")).unwrap();
            if std::env::var("MESURE_FICHE").is_ok() {
                crate::agents::agent_roster::save_by_user(&state, &serde_json::from_str(&lu("MESURE_FICHE")).unwrap()).unwrap();
            }
            let charte = crate::agents::agent_roster::bind(&state, "mesure", &agent).unwrap()["instructions"].as_str().unwrap_or_default().to_owned();
            let propres = std::env::var("MESURE_INSTRUCTIONS").map(|_| lu("MESURE_INSTRUCTIONS")).unwrap_or_default();
            format!("{propres}\n{charte}").trim().to_owned()
        }
        Err(_) => lu("MESURE_INSTRUCTIONS"),
    };
    let mut args = json!({
        "provider": provider, "cwd": espace, "spaceDir": espace, "conversation": "mesure",
        "autonomy": std::env::var("MESURE_AUTONOMIE").unwrap_or_else(|_| "auto".into()), "instructions": instructions,
    });
    if let Ok(model) = std::env::var("MESURE_MODEL") {
        args["model"] = json!(model);
    }
    if let Ok(effort) = std::env::var("MESURE_EFFORT") {
        args["effort"] = json!(effort);
    }
    let opened = session::start(&state, &args, Output::Events).await.unwrap();
    let handle = opened["handle"].as_str().unwrap().to_owned();
    // Le script `alfred` relance l’exécutable courant, ici le binaire de test : il relance le vrai `alfred`.
    if let Ok(exe) = std::env::var("MESURE_ALFRED") {
        let script = crate::entry::agent_cli::bin_dir(&state).join("alfred");
        std::fs::write(&script, format!("#!/bin/sh\nexec '{exe}' {} \"$@\"\n", crate::entry::agent_cli::CLI_FLAG)).unwrap();
    }
    // `MESURE_MESSAGE2` : un second message dans la même conversation, mesuré à part (relectures, contexte gardé).
    let mut messages = vec![lu("MESURE_MESSAGE")];
    if std::env::var("MESURE_MESSAGE2").is_ok() {
        messages.push(lu("MESURE_MESSAGE2"));
    }
    let mut tours = Vec::new();
    for texte in messages {
        tours.push(un_tour(&state, &mut events, &handle, &texte).await);
    }
    let _ = session::handle(&state, "agents.close", &json!({ "handle": handle })).await;
    let premier = tours[0].clone();
    let mut sortie = json!({
        "provider": provider, "secondes": premier["secondes"], "appels": premier["appels"], "activites": premier["activites"],
        "jetons": premier["jetons"], "reponse": premier["reponse"],
    });
    if let Some(suite) = tours.get(1) {
        sortie["suite"] = suite.clone();
    }
    let chemin = std::env::var("MESURE_SORTIE").unwrap_or_else(|_| "mesure.json".into());
    std::fs::write(&chemin, serde_json::to_string_pretty(&sortie).unwrap()).unwrap();
    for tour in &tours {
        println!("{provider} : {} appels en {} s → {chemin}", tour["appels"], tour["secondes"]);
    }
}

/// Envoie un message et relève le tour jusqu’à sa fin : durée, activités (une fois chacune), réponse.
async fn un_tour(
    state: &Arc<AppState>,
    events: &mut tokio::sync::broadcast::Receiver<crate::kernel::events::AppEvent>,
    handle: &str,
    texte: &str,
) -> Value {
    let debut = std::time::Instant::now();
    session::handle(state, "agents.send", &json!({ "handle": handle, "text": texte })).await.unwrap().unwrap();
    let mut activites: BTreeMap<String, Value> = BTreeMap::new();
    let mut ordre: Vec<String> = Vec::new();
    let mut reponse = String::new();
    let mut jetons = Value::Null;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(std::env::var("MESURE_SECONDES").ok().and_then(|text| text.parse().ok()).unwrap_or(1500));
    loop {
        let Ok(Ok(event)) = tokio::time::timeout_at(deadline, events.recv()).await else { break };
        if std::env::var("MESURE_TRACE").is_ok() {
            eprintln!("{} {}", event.name, event.payload.to_string().chars().take(400).collect::<String>());
        }
        if event.name != "agent:event" || event.payload["session"] != handle {
            continue;
        }
        let payload = &event.payload;
        match payload["type"].as_str() {
            Some("activity") => {
                let id = payload["itemId"].as_str().unwrap_or_default().to_owned();
                if !activites.contains_key(&id) {
                    ordre.push(id.clone());
                }
                // La dernière version de l’activité porte le titre et le détail complets.
                let lu = payload["content"].as_str().unwrap_or_default();
                let mut vue = json!({ "kind": payload["kind"], "title": payload["title"], "detail": payload["detail"], "etat": payload["status"], "octets": lu.len() });
                // Une commande en échec : le début de son message.
                if payload["status"] == "failed" {
                    vue["echec"] = json!(lu.chars().take(300).collect::<String>());
                }
                if let Some(actions) = payload.get("actions") {
                    vue["actions"] = actions.clone();
                }
                activites.insert(id, vue);
            }
            Some("message") => {
                if payload["replace"] == true {
                    reponse.clear();
                }
                reponse.push_str(payload["content"].as_str().unwrap_or_default());
            }
            Some("usage") => jetons = json!({ "lus": payload["input"], "ecrits": payload["output"] }),
            // Codex annonce « idle » à l’ouverture, avant le tour : la fin compte seulement après une activité.
            Some("status") if payload["status"] == "closed" => break,
            Some("status") if payload["status"] == "idle" && (!ordre.is_empty() || !reponse.is_empty()) => break,
            _ => {}
        }
    }
    let liste: Vec<Value> = ordre.iter().filter_map(|id| activites.get(id).cloned()).collect();
    json!({ "secondes": debut.elapsed().as_secs(), "appels": liste.len(), "activites": liste, "reponse": reponse, "jetons": jetons })
}

/// Durée d’un `check --module` sur la copie d’espace, sans agent.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "chronomètre check sur une copie d’espace"]
async fn chronometre_check() {
    let espace = std::env::var("MESURE_ESPACE").expect("MESURE_ESPACE manque");
    let data = tempfile::tempdir().unwrap();
    let state = AppState::new(data.path()).unwrap();
    crate::entry::server::start(state.clone()).await.unwrap();
    crate::entry::dispatch::dispatch(state.clone(), "space.open", json!({ "path": espace, "existing": true })).await.unwrap();
    fausse_interface(&state);
    let module = std::env::var("MESURE_MODULE").unwrap_or_else(|_| "jenkins".into());
    let debut = std::time::Instant::now();
    let report = crate::entry::agent_tools::call_tool(&state, "mesure", "check", &json!({ "module": module })).await;
    println!("check {module} : {} ms", debut.elapsed().as_millis());
    println!("{}", serde_json::to_string_pretty(&report.map_err(|error| error.message)).unwrap().chars().take(3000).collect::<String>());
}
