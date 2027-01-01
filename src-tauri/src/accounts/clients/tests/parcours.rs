//! Les clients, de la déclaration à l’appel, face à un service joué sur place.

use std::sync::Arc;
use serde_json::{json, Value};
use crate::accounts::permissions::Subject;
use crate::accounts::vault;
use crate::kernel::app_db;
use crate::kernel::state::AppState;
use super::testing::*;
use crate::accounts::clients::*;

const TOKEN: &str = "t0k3n-b34r3r-AAA";
const API_KEY: &str = "k3y-4p1-BBB";
const PASSWORD: &str = "p4ssw0rd-CCC";
const SECRETS: [&str; 6] =
    [TOKEN, API_KEY, PASSWORD, REMOTE_CLIENT_SECRET, "acc3ss-t0k3n", "YWxpY2U6cDRzc3cwcmQtQ0ND"];

async fn save_client(state: &Arc<AppState>, client: Value) -> Value {
    invoke(state, "clients.save", json!({ "client": client })).await.unwrap()
}

#[test]
fn a_sample_keeps_the_shape_and_little_text() {
    let long = "x".repeat(400);
    let short = shortened(&json!([{ "id": 1, "note": long }, { "id": 2 }, { "id": 3 }]), 0);
    assert_eq!((short[0]["id"].clone(), short[1].clone()), (json!(1), json!({ "id": 2 })));
    assert_eq!(short[2], json!("… 3 éléments en tout"));
    assert_eq!(short[0]["note"].as_str().unwrap().chars().count(), 161);
}

#[tokio::test]
async fn an_agent_sees_the_real_answer_of_a_path() {
    let (state, _dir) = test_state();
    let remote = remote().await;
    let base = format!("{}/api", remote.origin);
    save_client(&state, json!({ "id": "relais", "label": "Relais", "baseUrl": base, "testPath": "/texte", "auth": { "type": "none" } })).await;
    let args = json!({ "client": "relais", "path": "/lent" });
    let validated = crate::agents::agent_setup::validate_client(&state, &args).await.unwrap();
    assert_eq!(validated["reply"], json!({ "path": "/lent", "status": 200, "body": { "tickets": ["ALF-1"] } }), "{validated}");
    let without = crate::agents::agent_setup::validate_client(&state, &json!({ "client": "relais" })).await.unwrap();
    assert!(without.get("reply").is_none(), "{without}");
}

#[tokio::test]
async fn the_test_button_reads_the_client_test_path_and_explains_an_empty_root() {
    let (state, _dir) = test_state();
    let remote = remote().await;
    let base = format!("{}/api", remote.origin);
    let client = json!({ "id": "relais", "label": "Relais", "baseUrl": base, "auth": { "type": "none" } });
    save_client(&state, client.clone()).await;

    // Sans chemin de test, la racine : le service est joignable mais n’y a rien.
    let tested = invoke(&state, "clients.test", json!({ "id": "relais" })).await.unwrap();
    assert_eq!((tested["ok"].clone(), tested["status"].clone()), (json!(false), json!(404)));
    assert!(tested["message"].as_str().unwrap().contains("chemin de test"), "{tested}");
    assert_eq!(tested["reason"], json!("notFound"));

    // Avec un chemin de test, le bouton lit ce chemin.
    let mut with_path = client.clone();
    with_path["testPath"] = json!(" /texte ");
    let saved = save_client(&state, with_path).await;
    assert_eq!(saved["testPath"], json!("/texte"));
    let tested = invoke(&state, "clients.test", json!({ "id": "relais" })).await.unwrap();
    assert_eq!((tested["ok"].clone(), tested["status"].clone()), (json!(true), json!(200)));

    // Un chemin de test ne sort pas de l’adresse de base.
    for path in ["texte", "/../prive", "//ailleurs.example/x"] {
        let mut wrong = client.clone();
        wrong["testPath"] = json!(path);
        let error = invoke(&state, "clients.save", json!({ "client": wrong })).await.unwrap_err();
        assert!(error.message.contains("Chemin de test invalide"), "{path} : {}", error.message);
    }
}

/// Un broker MQTT : ses comptes ont une adresse mqtt://, ne reçoivent aucune requête web, et « Tester » ouvre une
/// vraie connexion MQTT avec l’identifiant et le mot de passe du coffre.
#[tokio::test]
async fn a_broker_account_has_an_mqtt_address_and_is_tested_by_an_mqtt_connection() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (state, _dir) = test_state();
    // Faux broker : accepte alice / son mot de passe, refuse le reste (code 4).
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buffer = vec![0u8; 512];
            let read = socket.read(&mut buffer).await.unwrap_or(0);
            let wanted = [b"\x00\x05alice\x00\x0c".as_slice(), PASSWORD.as_bytes()].concat();
            let code = if buffer[..read].windows(wanted.len()).any(|w| w == wanted.as_slice()) { 0 } else { 4 };
            let _ = socket.write_all(&[0x20, 0x02, 0x00, code]).await;
        }
    });
    let secret = unique("broker");
    invoke(&state, "vault.save", json!({ "id": secret, "label": "Broker", "kind": "basic", "meta": { "username": "alice" }, "secrets": { "password": PASSWORD } }))
        .await
        .unwrap();
    let saved = save_client(
        &state,
        json!({ "id": "broker", "label": "Broker MQTT", "schemes": ["MQTT", "mqtts", "ws", "wss"], "methods": [
            { "id": "identifiant", "label": "Identifiant", "type": "basic" },
            { "id": "anonyme", "label": "Sans identifiant", "type": "none" },
        ] }),
    )
    .await;
    assert_eq!(saved["schemes"], json!(["mqtt", "mqtts", "ws", "wss"]));
    let add = |id: &str, url: &str, method: &str| {
        json!({ "client": "broker", "create": true, "instance": { "id": id, "label": id, "url": url, "method": method, "secret": secret } })
    };
    // Une adresse web, ou un schéma non déclaré, est refusée pour ce client.
    for url in ["https://broker.exemple.fr", "amqp://broker.exemple.fr:5672", "mqtt://alice:x@broker.exemple.fr:1883"] {
        assert!(invoke(&state, "clients.saveInstance", add("faux", url, "identifiant")).await.is_err(), "{url}");
    }
    let url = format!("mqtt://127.0.0.1:{port}");
    invoke(&state, "clients.saveInstance", add("local", &url, "identifiant")).await.unwrap();

    let tested = invoke(&state, "clients.test", json!({ "id": "broker", "instance": "local" })).await.unwrap();
    assert_eq!(tested["ok"], json!(true), "{tested}");
    assert!(tested["message"].as_str().unwrap().contains("accepte"), "{tested}");
    invoke(&state, "vault.save", json!({ "id": secret, "label": "Broker", "kind": "basic", "meta": { "username": "alice" }, "secrets": { "password": "faux-mot-de-passe" } }))
        .await
        .unwrap();
    let tested = invoke(&state, "clients.test", json!({ "id": "broker", "instance": "local" })).await.unwrap();
    assert_eq!((tested["ok"].clone(), tested["reason"].clone()), (json!(false), json!("refused")), "{tested}");

    // Aucune requête web vers un compte de broker.
    let subject = function_subject("mqtt");
    grant(&state, &subject, "broker");
    let error = request(&state, &subject, "broker", json!({ "path": "/" })).await.unwrap_err();
    assert!(error.message.contains("outil en ligne de commande"), "{}", error.message);

    // Le parcours de configuration vérifie l’hôte et le port avant d’enregistrer le compte.
    let probed = invoke(&state, "clients.probe", json!({ "url": url, "schemes": ["mqtt"] })).await.unwrap();
    assert_eq!(probed["ok"], json!(true), "{probed}");
    assert!(invoke(&state, "clients.probe", json!({ "url": url })).await.is_err());
}

/// Le chemin de test reçoit les paramètres du compte (`{realm}` de Keycloak…), comme le chemin d’une requête.
#[tokio::test]
async fn the_test_path_receives_the_account_params() {
    let (state, _dir) = test_state();
    let remote = remote().await;
    let base = format!("{}/api", remote.origin);
    save_client(
        &state,
        json!({ "id": "royaumes", "label": "Royaumes", "testPath": "/{zone}",
            "methods": [{ "id": "ouvert", "label": "Ouvert", "type": "none", "params": [{ "id": "zone", "label": "Zone" }] }],
            "instances": [{ "id": "a", "label": "A", "url": base, "method": "ouvert", "params": { "zone": "texte" } }] }),
    )
    .await;
    let tested = invoke(&state, "clients.test", json!({ "id": "royaumes", "instance": "a" })).await.unwrap();
    assert_eq!((tested["ok"].clone(), tested["status"].clone()), (json!(true), json!(200)), "{tested}");
}

/// Le parcours de configuration dit pourquoi un test échoue, vérifie une adresse avant tout compte, et garde
/// l’aide de chaque méthode (consigne, page du jeton, adresse d’exemple, application OAuth).
#[tokio::test]
async fn the_setup_flow_learns_why_a_test_failed_and_whether_an_address_answers() {
    let (state, _dir) = test_state();
    let remote = remote().await;
    let base = format!("{}/api", remote.origin);
    save_client(&state, json!({ "id": "garde", "label": "Garde", "baseUrl": base, "testPath": "/protected", "auth": { "type": "none" } }))
        .await;
    let tested = invoke(&state, "clients.test", json!({ "id": "garde" })).await.unwrap();
    assert_eq!((tested["ok"].clone(), tested["reason"].clone()), (json!(false), json!("refused")), "{tested}");
    // La raison est gardée avec le test : l’écran la lit sans dépendre de la langue du message.
    let listed = invoke(&state, "clients.list", json!({})).await.unwrap();
    let garde = listed["clients"].as_array().unwrap().iter().find(|client| client["id"] == "garde").unwrap().clone();
    assert_eq!(garde["instances"][0]["lastTest"]["reason"], json!("refused"), "{garde}");

    // Une adresse qui répond, même par une erreur, est joignable ; une adresse fermée ne l’est pas.
    let answered = invoke(&state, "clients.probe", json!({ "url": format!("{base}/rien") })).await.unwrap();
    assert_eq!(answered["ok"], json!(true), "{answered}");
    let closed = {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        listener.local_addr().unwrap().port()
    };
    let silent =
        invoke(&state, "clients.probe", json!({ "url": format!("http://127.0.0.1:{closed}/api") })).await.unwrap();
    assert_eq!((silent["ok"].clone(), silent["reason"].clone()), (json!(false), json!("unreachable")), "{silent}");
    assert!(invoke(&state, "clients.probe", json!({ "url": "http://exemple.com" })).await.is_err());

    let saved = save_client(
        &state,
        json!({ "id": "suivi", "label": "Suivi", "methods": [
            { "id": "jeton", "label": "Jeton", "type": "bearer", "help": " Profil → Jetons. ", "tokenPage": "{url}/profil/jetons", "urlExample": "https://suivi.acme.fr", "clientId": "ignoré" },
            { "id": "sso", "label": "SSO", "type": "oauth2", "authorizationUrl": "{url}/authorize", "tokenUrl": "{url}/token", "clientId": "app-publique" }
        ] }),
    )
    .await;
    let methods = &saved["methods"];
    assert_eq!(methods[0]["help"], json!("Profil → Jetons."));
    assert_eq!(methods[0]["tokenPage"], json!("{url}/profil/jetons"));
    assert_eq!(methods[0]["urlExample"], json!("https://suivi.acme.fr"));
    assert_eq!(methods[0].get("clientId"), None, "un identifiant d’application n’a de sens que pour OAuth");
    assert_eq!(methods[1]["clientId"], json!("app-publique"));
    let error = invoke(
        &state,
        "clients.save",
        json!({ "client": { "id": "suivi", "label": "Suivi", "methods": [{ "id": "jeton", "type": "bearer", "tokenPage": "javascript:alert(1)" }] } }),
    )
    .await
    .unwrap_err();
    assert!(error.message.contains("page du jeton"), "{}", error.message);
}

/// Cloisonnement : une page ou un panneau ne joint jamais un service par son client, même accordé ; seules les
/// fonctions du module le font, et la page reçoit la consigne de passer par elles.
#[tokio::test]
async fn a_page_reaches_a_service_only_through_a_function() {
    let (state, _dir) = test_state();
    let remote = remote().await;
    let client = json!({ "id": "public", "label": "Public", "baseUrl": format!("{}/api", remote.origin), "auth": { "type": "none" } });
    assert_eq!(save_client(&state, client).await["status"], json!("ready"));
    let page = page_subject("crm");
    let mut panel = page_subject("crm");
    panel.kind = "panel".to_string();
    grant(&state, &page, "public");
    for subject in [&page, &panel] {
        let error = request(&state, subject, "public", json!({ "path": "/echo" })).await.unwrap_err();
        assert!(error.message.contains("functions.call(\"crm/<fonction>\""), "{}", error.message);
    }
    assert!(remote.state.seen.lock().unwrap().is_empty(), "le service n’a pas été appelé");
    let function = function_subject("crm");
    grant(&state, &function, "public");
    assert!(request(&state, &function, "public", json!({ "path": "/echo" })).await.is_ok());
}

/// Une lecture demandée avec `cache` est servie par Alfred pendant sa durée, sans rappeler le service ; une
/// écriture, une autre page de requête ou un autre module passent toujours par le service.
#[tokio::test]
async fn a_cached_read_spares_the_service() {
    let (state, _dir) = test_state();
    let remote = remote().await;
    let base = format!("{}/api", remote.origin);
    let subject = function_subject("crm");
    let other = function_subject("suivi");
    let client = json!({ "id": "public", "label": "Public", "baseUrl": base, "auth": { "type": "none" } });
    assert_eq!(save_client(&state, client).await["status"], json!("ready"));
    grant(&state, &subject, "public");
    grant(&state, &other, "public");
    let calls = || remote.state.seen.lock().unwrap().len();

    let first = request(&state, &subject, "public", json!({ "path": "/echo", "query": { "q": 1 }, "cache": 60 })).await.unwrap();
    assert!(first.get("cached").is_none());
    let again = request(&state, &subject, "public", json!({ "path": "/echo", "query": { "q": 1 }, "cache": 60 })).await.unwrap();
    assert_eq!(again["cached"], json!(true));
    assert_eq!(again["body"], first["body"]);
    assert_eq!(calls(), 1);

    request(&state, &subject, "public", json!({ "path": "/echo", "query": { "q": 2 }, "cache": 60 })).await.unwrap();
    request(&state, &other, "public", json!({ "path": "/echo", "query": { "q": 1 }, "cache": 60 })).await.unwrap();
    request(&state, &subject, "public", json!({ "method": "POST", "path": "/echo", "query": { "q": 1 }, "cache": 60 })).await.unwrap();
    request(&state, &subject, "public", json!({ "path": "/echo", "query": { "q": 1 } })).await.unwrap();
    assert_eq!(calls(), 5, "autre requête, autre module, écriture, sans cache : le service est appelé");

    let cleared = invoke(&state, "frame.clients.clearCache", json!({ "subject": subject, "client": "public" })).await.unwrap();
    assert_eq!(cleared["cleared"], json!(2));
    request(&state, &subject, "public", json!({ "path": "/echo", "query": { "q": 1 }, "cache": 60 })).await.unwrap();
    assert_eq!(calls(), 6);
}

/// Deux fonctions de deux modules lisent en même temps la même ressource du même compte : une seule requête part,
/// et chacune reçoit la réponse. Une écriture prévient les coquilles (`clients:changed`).
#[tokio::test]
async fn identical_reads_in_flight_reach_the_service_once() {
    let (state, _dir) = test_state();
    let remote = remote().await;
    let base = format!("{}/api", remote.origin);
    let crm = function_subject("crm");
    let suivi = function_subject("suivi");
    let client = json!({ "id": "public", "label": "Public", "baseUrl": base, "auth": { "type": "none" } });
    assert_eq!(save_client(&state, client).await["status"], json!("ready"));
    grant(&state, &crm, "public");
    grant(&state, &suivi, "public");

    let read = json!({ "path": "/lent", "query": { "jql": "assignee = currentUser()" } });
    let (first, second) =
        tokio::join!(request(&state, &crm, "public", read.clone()), request(&state, &suivi, "public", read.clone()));
    assert_eq!(remote.state.slow_reads.load(std::sync::atomic::Ordering::SeqCst), 1, "une seule requête");
    assert_eq!(first.unwrap()["body"], json!({ "tickets": ["ALF-1"] }));
    assert_eq!(second.unwrap()["body"], json!({ "tickets": ["ALF-1"] }));
    // Une fois la réponse reçue, rien n’est gardé : la lecture suivante rappelle le service.
    request(&state, &crm, "public", read).await.unwrap();
    assert_eq!(remote.state.slow_reads.load(std::sync::atomic::Ordering::SeqCst), 2);

    let mut events = state.events.subscribe();
    request(&state, &crm, "public", json!({ "method": "POST", "path": "/echo", "body": { "texte": "vu" } }))
        .await
        .unwrap();
    let event = loop {
        let event = events.recv().await.unwrap();
        if event.name == crate::functions::function_results::CLIENT_CHANGED {
            break event;
        }
    };
    assert_eq!(event.payload["module"], json!("crm"));
    assert_eq!(event.payload["client"], json!("public"));
    assert!(event.payload.get("function").is_none(), "fonction TypeScript : nom inconnu du cœur");
}

#[tokio::test]
async fn every_auth_type_reaches_the_service_without_leaking_its_secret() {
    let (state, _dir) = test_state();
    let remote = remote().await;
    let base = format!("{}/api", remote.origin);
    let subject = function_subject("crm");
    let mut outputs: Vec<Value> = Vec::new();

    let (token_id, key_id, basic_id, machine_id) =
        (unique("jeton"), unique("cle"), unique("compte"), unique("machine"));
    for entry in [
        json!({ "id": token_id, "label": "Jeton", "kind": "token", "secrets": { "value": TOKEN } }),
        json!({ "id": key_id, "label": "Clé", "kind": "token", "secrets": { "value": API_KEY } }),
        json!({ "id": basic_id, "label": "Compte", "kind": "basic", "meta": { "username": "alice" }, "secrets": { "password": PASSWORD } }),
        json!({ "id": machine_id, "label": "Machine", "kind": "clientCredentials", "meta": { "clientId": REMOTE_CLIENT_ID }, "secrets": { "clientSecret": REMOTE_CLIENT_SECRET } }),
    ] {
        outputs.push(invoke(&state, "vault.save", entry).await.unwrap());
    }
    for client in [
        json!({ "id": "public", "label": "Public", "baseUrl": base, "auth": { "type": "none" }, "headers": { "Accept": "application/json" } }),
        json!({ "id": "porteur", "label": "Porteur", "baseUrl": base, "auth": { "type": "bearer", "secret": token_id } }),
        json!({ "id": "entete", "label": "En-tête", "baseUrl": base, "auth": { "type": "apiKey", "secret": key_id, "header": "X-Api-Key", "prefix": "Token " } }),
        json!({ "id": "parametre", "label": "Paramètre", "baseUrl": base, "auth": { "type": "apiKey", "secret": key_id, "queryParam": "api_key" } }),
        json!({ "id": "basique", "label": "Basique", "baseUrl": base, "auth": { "type": "basic", "secret": basic_id } }),
        json!({ "id": "machine", "label": "Machine", "baseUrl": base, "auth": { "type": "clientCredentials", "secret": machine_id, "tokenUrl": format!("{}/token", remote.origin), "scopes": ["lecture"] } }),
    ] {
        let id = client["id"].as_str().unwrap().to_string();
        let saved = save_client(&state, client).await;
        assert_eq!(saved["status"], json!("ready"), "{id}");
        grant(&state, &subject, &id);
        outputs.push(saved);
    }

    // Sans authentification : en-têtes fixes du client, en-têtes et paramètres de la page, corps JSON.
    let response = request(
        &state,
        &subject,
        "public",
        json!({ "method": "POST", "path": "/echo/tickets?tri=date", "query": { "page": 2, "ouvert": true }, "headers": { "X-Trace": "abc" }, "body": { "titre": "Bonjour" } }),
    )
    .await
    .unwrap();
    assert_eq!((response["status"].clone(), response["ok"].clone()), (json!(200), json!(true)));
    assert_eq!(response["body"]["path"], json!("/api/echo/tickets"));
    assert_eq!(response["headers"]["content-type"], json!("application/json"));
    assert!(response["headers"].get("set-cookie").is_none());
    let seen = remote.last();
    assert_eq!(seen.method, "POST");
    assert!(seen.query.starts_with("tri=date&"), "{}", seen.query);
    assert!(seen.query.contains("page=2") && seen.query.contains("ouvert=true"), "{}", seen.query);
    assert_eq!(seen.headers["accept"], "application/json");
    assert_eq!(seen.headers["x-trace"], "abc");
    assert_eq!(seen.headers["content-type"], "application/json");
    assert_eq!(seen.body, r#"{"titre":"Bonjour"}"#);
    assert!(!seen.headers.contains_key("authorization"));
    outputs.push(response);

    // Jeton porteur. Le service renvoie la requête en écho : la page reçoit la réponse sans le secret.
    let response = request(&state, &subject, "porteur", json!({ "path": "/echo" })).await.unwrap();
    assert_eq!(remote.last().headers["authorization"], format!("Bearer {TOKEN}"));
    assert_eq!(response["body"]["headers"]["authorization"], json!(format!("Bearer {MASK}")));
    assert_eq!(response["headers"]["x-echo-authorization"], json!(format!("Bearer {MASK}")));
    outputs.push(response);

    // Clé d’API dans un en-tête, avec préfixe, puis dans un paramètre d’URL.
    outputs.push(request(&state, &subject, "entete", json!({ "path": "/echo" })).await.unwrap());
    assert_eq!(remote.last().headers["x-api-key"], format!("Token {API_KEY}"));
    outputs.push(
        request(&state, &subject, "parametre", json!({ "path": "/echo", "query": { "q": "a b" } })).await.unwrap(),
    );
    assert_eq!(remote.last().query, format!("q=a+b&api_key={API_KEY}"));

    // Identifiant et mot de passe.
    outputs.push(request(&state, &subject, "basique", json!({ "path": "/echo" })).await.unwrap());
    assert_eq!(remote.last().headers["authorization"], "Basic YWxpY2U6cDRzc3cwcmQtQ0ND");

    // Identifiants d’application : le jeton est demandé une fois puis réutilisé.
    let response = request(&state, &subject, "machine", json!({ "path": "/protected" })).await.unwrap();
    assert_eq!(response["body"], json!({ "user": "alice" }));
    request(&state, &subject, "machine", json!({ "path": "/protected" })).await.unwrap();
    assert_eq!(remote.token_grants(), ["client_credentials"]);
    assert_eq!(remote.state.token_requests.lock().unwrap()[0]["scope"], "lecture");
    outputs.push(response);

    // Une réponse qui n’est pas du JSON revient en texte.
    let response = request(&state, &subject, "public", json!({ "path": "/texte" })).await.unwrap();
    assert_eq!(response["body"], json!("bonjour"));

    // Le bouton Tester et la liste des réglages ne révèlent rien non plus.
    let tested = invoke(&state, "clients.test", json!({ "id": "porteur", "path": "/echo" })).await.unwrap();
    assert_eq!((tested["ok"].clone(), tested["status"].clone()), (json!(true), json!(200)));
    outputs.push(tested);
    outputs.push(invoke(&state, "clients.list", json!({})).await.unwrap());
    outputs.push(invoke(&state, "vault.list", json!({})).await.unwrap());

    // Journal : une ligne par requête, sans paramètres ni authentification.
    let journal = {
        let db = state.app_db.lock().unwrap();
        app_db::read_journal(&db, &state.space().unwrap().root.to_string_lossy(), Some("client"), 50).unwrap()
    };
    assert_eq!(journal.len(), 9);
    let line = journal.iter().find(|line| line["subject"] == json!("parametre")).unwrap();
    assert_eq!(line["summary"], json!("GET /echo → 200"));
    assert_eq!(line["status"], json!("ok"));
    assert_eq!(line["detail"]["requester"], json!("crm/*"));
    assert!(journal.iter().any(|line| line["summary"] == json!("POST /echo/tickets → 200")));
    assert!(journal.iter().any(|line| line["detail"]["requester"] == json!("Réglages")));

    assert_no_leak("réponses", &Value::Array(outputs).to_string(), &SECRETS);
    assert_no_leak("journal", &Value::Array(journal).to_string(), &SECRETS);
    // Le fichier versionné du client ne contient que l’identifiant de l’entrée du coffre.
    let file = std::fs::read_to_string(state.space().unwrap().root.join("clients/porteur.json")).unwrap();
    assert!(file.contains(&token_id));
    assert_no_leak("fichier du client", &file, &SECRETS);
}

#[tokio::test]
async fn a_page_cannot_leave_the_base_address_or_set_the_authentication() {
    let (state, _dir) = test_state();
    let remote = remote().await;
    let subject = function_subject("crm");
    let key_id = unique("cle");
    invoke(
        &state,
        "vault.save",
        json!({ "id": key_id, "label": "Clé", "kind": "token", "secrets": { "value": API_KEY } }),
    )
    .await
    .unwrap();
    save_client(
        &state,
        json!({ "id": "api", "label": "API", "baseUrl": format!("{}/api/", remote.origin), "auth": { "type": "apiKey", "secret": key_id, "header": "X-Api-Key" } }),
    )
    .await;
    save_client(
        &state,
        json!({ "id": "param", "label": "Param", "baseUrl": format!("{}/api", remote.origin), "auth": { "type": "apiKey", "secret": key_id, "queryParam": "api_key" } }),
    )
    .await;
    grant(&state, &subject, "api");
    grant(&state, &subject, "param");

    // Le chemin normal passe, y compris un « @ » dans un paramètre.
    request(&state, &subject, "api", json!({ "path": "/echo/a%20b", "query": { "mail": "a@b.fr" } }))
        .await
        .unwrap();
    assert_eq!(remote.last().path, "/api/echo/a%20b");

    let elsewhere = format!("{}/prive", remote.origin);
    let escapes = [
        elsewhere.as_str(),
        "https://ailleurs.exemple.com/x",
        "//ailleurs.exemple.com/x",
        "/echo//ailleurs.exemple.com",
        "/../prive",
        "/echo/../../prive",
        "/echo/%2e%2e/%2E%2e/prive",
        "/echo/..%2f..%2fprive",
        "/.%2e/prive",
        "/echo\\..\\prive",
        "/@ailleurs.exemple.com/x",
        "/echo@ailleurs.exemple.com",
        "echo",
        "../prive",
        "/echo\t/x",
        "/echo#ancre",
    ];
    for path in escapes {
        let error = request(&state, &subject, "api", json!({ "path": path })).await.unwrap_err();
        assert!(error.message.starts_with("Chemin refusé"), "{path} : {}", error.message);
    }
    assert!(!remote.seen_paths().iter().any(|path| path.contains("prive")), "{:?}", remote.seen_paths());
    assert_eq!(remote.seen_paths().len(), 1, "aucune requête refusée ne doit partir");

    // La page ne fixe ni l’authentification, ni l’hôte, ni la clé du client.
    for header in ["Authorization", "cookie", "Host", "x-api-key", "Proxy-Authorization"] {
        let error = request(&state, &subject, "api", json!({ "path": "/echo", "headers": { header: "forgé" } }))
            .await
            .unwrap_err();
        assert!(error.message.contains("fixé par Alfred"), "{header} : {}", error.message);
    }
    let error = request(&state, &subject, "param", json!({ "path": "/echo", "query": { "api_key": "forgée" } }))
        .await
        .unwrap_err();
    assert!(error.message.contains("fixé par Alfred"), "{}", error.message);
    let error = request(&state, &subject, "param", json!({ "path": "/echo?api_key=forgée" })).await.unwrap_err();
    assert!(error.message.contains("fixé par Alfred"), "{}", error.message);
    let error = request(&state, &subject, "api", json!({ "method": "TRACE", "path": "/echo" })).await.unwrap_err();
    assert!(error.message.contains("Méthode HTTP"), "{}", error.message);
    assert_eq!(remote.seen_paths().len(), 1);

    // Un client inconnu, ou un nom qui viserait un autre fichier, donne une erreur claire.
    for name in ["inconnu", "../alfred", "api/../api"] {
        let error = request(&state, &subject, name, json!({ "path": "/echo" })).await.unwrap_err();
        assert!(error.message.contains("n’existe pas dans cet espace"), "{name} : {}", error.message);
    }

    // Les refus sont journalisés comme des échecs, sans rien de la clé.
    let journal = {
        let db = state.app_db.lock().unwrap();
        app_db::read_journal(&db, &state.space().unwrap().root.to_string_lossy(), Some("client"), 100).unwrap()
    };
    assert!(journal.iter().any(
        |line| line["status"] == json!("error") && line["summary"].as_str().unwrap().contains("Chemin refusé")
    ));
    assert_no_leak("journal", &Value::Array(journal).to_string(), &[API_KEY]);
}

#[tokio::test]
async fn redirects_stay_on_the_origin_and_large_or_failed_responses_are_explicit() {
    let (state, _dir) = test_state();
    let remote = remote().await;
    let subject = function_subject("crm");
    let token_id = unique("jeton");
    invoke(
        &state,
        "vault.save",
        json!({ "id": token_id, "label": "Jeton", "kind": "token", "secrets": { "value": TOKEN } }),
    )
    .await
    .unwrap();
    save_client(
        &state,
        json!({ "id": "api", "label": "API", "baseUrl": format!("{}/api", remote.origin), "auth": { "type": "apiKey", "secret": token_id, "header": "X-Api-Key" } }),
    )
    .await;
    grant(&state, &subject, "api");

    // Même origine : la redirection est suivie.
    let response = request(&state, &subject, "api", json!({ "path": "/vers-la-meme-origine" })).await.unwrap();
    assert_eq!(response["status"], json!(200));
    assert_eq!(remote.last().query, "suivi=oui");

    // Autre origine : la redirection est rendue telle quelle, et la clé ne part pas.
    let before = remote.seen_paths().len();
    let response = request(&state, &subject, "api", json!({ "path": "/vers-ailleurs" })).await.unwrap();
    assert_eq!(response["status"], json!(302));
    assert_eq!(response["ok"], json!(false));
    assert!(response["headers"]["location"].as_str().unwrap().starts_with("http://localhost:"));
    assert_eq!(remote.seen_paths().len(), before, "la redirection vers une autre origine ne doit pas être suivie");

    // Réponse de plus de 20 Mo : refusée, avec un message clair.
    let error = request(&state, &subject, "api", json!({ "path": "/enorme" })).await.unwrap_err();
    assert!(error.message.contains("20 Mo"), "{}", error.message);

    // Service injoignable : l’erreur ne contient ni l’adresse complète ni la clé passée en paramètre.
    let closed = {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        listener.local_addr().unwrap().port()
    };
    save_client(
        &state,
        json!({ "id": "eteint", "label": "Éteint", "baseUrl": format!("http://127.0.0.1:{closed}"), "auth": { "type": "apiKey", "secret": token_id, "queryParam": "cle" } }),
    )
    .await;
    grant(&state, &subject, "eteint");
    let error = request(&state, &subject, "eteint", json!({ "path": "/x" })).await.unwrap_err();
    assert!(error.message.starts_with("Connexion au service impossible"), "{}", error.message);
    assert_no_leak("erreur réseau", &error.message, &[TOKEN, "cle="]);
    let tested = invoke(&state, "clients.test", json!({ "id": "eteint" })).await.unwrap();
    assert_eq!(tested["ok"], json!(false));
    assert_eq!(tested["reason"], json!("unreachable"), "{tested}");
    assert_no_leak("test", &tested.to_string(), &[TOKEN, "cle="]);
}

#[tokio::test]
async fn a_rejected_application_token_is_renewed_once() {
    let (state, _dir) = test_state();
    let remote = remote().await;
    let subject = function_subject("crm");
    let machine_id = unique("machine");
    invoke(
        &state,
        "vault.save",
        json!({ "id": machine_id, "label": "Machine", "kind": "clientCredentials", "meta": { "clientId": REMOTE_CLIENT_ID }, "secrets": { "clientSecret": REMOTE_CLIENT_SECRET } }),
    )
    .await
    .unwrap();
    save_client(
        &state,
        json!({ "id": "machine", "label": "Machine", "baseUrl": format!("{}/api", remote.origin), "auth": { "type": "clientCredentials", "secret": machine_id, "tokenUrl": format!("{}/token", remote.origin) } }),
    )
    .await;
    grant(&state, &subject, "machine");

    request(&state, &subject, "machine", json!({ "path": "/protected" })).await.unwrap();
    // Le service révoque le jeton avant son expiration : 401, nouveau jeton, nouvelle tentative.
    remote.revoke_access_tokens();
    let response = request(&state, &subject, "machine", json!({ "path": "/protected" })).await.unwrap();
    assert_eq!(response["status"], json!(200));
    assert_eq!(remote.token_grants().len(), 2);
    assert_eq!(remote.last().headers["authorization"], "Bearer acc3ss-t0k3n-2");

    // Jeton expiré d’après le coffre : renouvelé avant même d’appeler le service.
    let mut secret = vault::read_secret(&machine_id).unwrap().unwrap();
    secret["expiresAt"] = json!(1);
    vault::write_secret(&machine_id, &secret).unwrap();
    let calls = remote.seen_paths().len();
    request(&state, &subject, "machine", json!({ "path": "/protected" })).await.unwrap();
    assert_eq!(remote.token_grants().len(), 3);
    assert_eq!(remote.seen_paths().len(), calls + 1);

    // Un secret client refusé donne une erreur lisible, qui ne cite pas le secret.
    invoke(
        &state,
        "vault.save",
        json!({ "id": machine_id, "label": "Machine", "kind": "clientCredentials", "meta": { "clientId": REMOTE_CLIENT_ID }, "secrets": { "clientSecret": "m4uv41s-s3cr3t" } }),
    )
    .await
    .unwrap();
    let error = request(&state, &subject, "machine", json!({ "path": "/protected" })).await.unwrap_err();
    assert!(error.message.contains("Secret client refusé"), "{}", error.message);
    assert_no_leak("erreur", &format!("{} {:?}", error.message, error.detail), &["m4uv41s-s3cr3t"]);
}

#[tokio::test]
async fn settings_save_list_bind_and_delete_clients() {
    let (state, _dir) = test_state();
    let space = state.space().unwrap();
    let subject = function_subject("crm");

    // Validation à l’enregistrement.
    let refusals = [
        (
            json!({ "id": "Jira!", "label": "Jira", "baseUrl": "https://jira.exemple.com" }),
            "Identifiant de client invalide",
        ),
        (json!({ "id": "jira", "label": " ", "baseUrl": "https://jira.exemple.com" }), "libellé"),
        (json!({ "id": "jira", "label": "Jira", "baseUrl": "http://jira.exemple.com" }), "https://"),
        (
            json!({ "id": "jira", "label": "Jira", "baseUrl": "https://alice:secret@jira.exemple.com" }),
            "identifiants",
        ),
        (json!({ "id": "jira", "label": "Jira", "baseUrl": "ftp://jira.exemple.com" }), "https://"),
        (
            json!({ "id": "jira", "label": "Jira", "baseUrl": "https://jira.exemple.com", "headers": { "Authorization": "Bearer x" } }),
            "coffre",
        ),
        (
            json!({ "id": "jira", "label": "Jira", "baseUrl": "https://jira.exemple.com", "auth": { "type": "apiKey", "secret": "cle" } }),
            "clé d’API",
        ),
        (
            json!({ "id": "jira", "label": "Jira", "baseUrl": "https://jira.exemple.com", "auth": { "type": "oauth2", "secret": "sso", "tokenUrl": "https://sso.exemple.com/token" } }),
            "adresse d’autorisation",
        ),
        (
            json!({ "id": "jira", "label": "Jira", "baseUrl": "https://jira.exemple.com", "auth": { "type": "clientCredentials", "secret": "sso", "tokenUrl": "http://sso.exemple.com/token" } }),
            "https://",
        ),
    ];
    for (client, expected) in refusals {
        let error = invoke(&state, "clients.save", json!({ "client": client })).await.unwrap_err();
        assert!(error.message.contains(expected), "{} ≠ {expected}", error.message);
    }

    // http est admis vers le poste ; les champs sans objet pour le type d’authentification sont retirés.
    let saved = save_client(
        &state,
        json!({ "label": "Jira Interne", "baseUrl": " http://localhost:8080/rest ", "auth": { "type": "bearer", "secret": "jeton-absent", "header": "X-Vieux", "tokenUrl": "https://x.exemple.com" } }),
    )
    .await;
    assert_eq!(saved["id"], json!("jira-interne"));
    assert_eq!(saved["status"], json!("missingSecret"));
    let file: Value =
        serde_json::from_str(&std::fs::read_to_string(space.root.join("clients/jira-interne.json")).unwrap())
            .unwrap();
    assert_eq!(
        file,
        json!({ "id": "jira-interne", "label": "Jira Interne", "baseUrl": "http://localhost:8080/rest", "auth": { "type": "bearer", "secret": "jeton-absent" } })
    );
    assert!(crate::platform::git::log(&space.root, 5, None).unwrap().is_empty(), "aucun commit dans l’espace");
    let duplicate = invoke(&state, "clients.save", json!({ "create": true, "client": { "id": "jira-interne", "label": "Autre", "baseUrl": "https://x.exemple.com" } }))
        .await
        .unwrap_err();
    assert!(duplicate.message.contains("déjà"));

    // Sans secret, la requête d’une page explique quoi faire.
    grant(&state, &subject, "jira-interne");
    let error = request(&state, &subject, "jira-interne", json!({ "path": "/x" })).await.unwrap_err();
    assert!(error.message.contains("Réglages › Comptes"), "{}", error.message);

    // Un module demande un client « jira » : sans liaison ni client de ce nom, la demande reste à relier.
    std::fs::create_dir_all(space.root.join("modules/crm")).unwrap();
    std::fs::write(
        space.root.join("modules/crm/module.json"),
        json!({ "id": "crm", "name": "CRM", "version": "0.1.0", "clients": [{ "id": "jira", "label": "Jira", "baseUrl": "https://jira.exemple.com", "auth": "bearer" }] }).to_string(),
    )
    .unwrap();
    std::fs::write(space.root.join("clients/casse.json"), "{ pas du json").unwrap();
    let listed = invoke(&state, "clients.list", json!({})).await.unwrap();
    assert_eq!(listed["needs"][0]["key"], json!("crm/jira"));
    assert_eq!(listed["needs"][0]["client"], Value::Null);
    assert_eq!(listed["needs"][0]["auth"], json!("bearer"));
    let broken =
        listed["clients"].as_array().unwrap().iter().find(|client| client["id"] == json!("casse")).unwrap();
    assert_eq!(broken["status"], json!("invalid"));
    let error = request(&state, &subject, "jira", json!({ "path": "/x" })).await.unwrap_err();
    assert!(error.message.contains("crm/jira"), "{}", error.message);

    // Liaison : la demande du module passe par le client choisi.
    let unknown =
        invoke(&state, "clients.bind", json!({ "need": "crm/jira", "client": "absent" })).await.unwrap_err();
    assert!(unknown.message.contains("n’existe pas"));
    let bound =
        invoke(&state, "clients.bind", json!({ "need": "crm/jira", "client": "jira-interne" })).await.unwrap();
    assert_eq!(bound["bindings"], json!({ "crm/jira": "jira-interne" }));
    assert_eq!(space.manifest().unwrap().bindings["crm/jira"], "jira-interne");
    let listed = invoke(&state, "clients.list", json!({})).await.unwrap();
    assert_eq!(listed["needs"][0]["client"], json!("jira-interne"));
    let client =
        listed["clients"].as_array().unwrap().iter().find(|client| client["id"] == json!("jira-interne")).unwrap();
    assert_eq!(client["usedBy"][0]["key"], json!("crm/jira"));
    let error = request(&state, &subject, "jira", json!({ "path": "/x" })).await.unwrap_err();
    assert!(
        error.message.contains("Réglages › Comptes"),
        "la liaison doit mener au client relié : {}",
        error.message
    );

    // Suppression : le fichier et la liaison disparaissent.
    invoke(&state, "clients.delete", json!({ "id": "jira-interne" })).await.unwrap();
    assert!(!space.root.join("clients/jira-interne.json").exists());
    assert!(space.manifest().unwrap().bindings.is_empty());
    assert!(invoke(&state, "clients.delete", json!({ "id": "jira-interne" })).await.is_err());
    assert!(crate::platform::git::log(&space.root, 5, None).unwrap().is_empty(), "aucun commit dans l’espace");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_uses_the_client_of_a_module_it_requires_without_asking() {
    let (state, _dir) = test_state();
    let remote = remote().await;
    let space = state.space().unwrap();
    let base = format!("{}/api", remote.origin);
    let saved = save_client(&state, json!({ "id": "hubspot-equipe", "label": "HubSpot", "baseUrl": base, "auth": { "type": "none" } })).await;
    assert_eq!(saved["status"], json!("ready"));
    let write = |id: &str, manifest: Value| {
        std::fs::create_dir_all(space.root.join(format!("modules/{id}"))).unwrap();
        std::fs::write(space.root.join(format!("modules/{id}/module.json")), manifest.to_string()).unwrap();
    };
    write("crm", json!({ "id": "crm", "name": "CRM", "version": "1.0.0", "clients": [{ "id": "hubspot", "label": "HubSpot" }] }));
    write("devis", json!({ "id": "devis", "name": "Devis", "version": "0.1.0", "requires": [{ "module": "crm" }] }));
    write("autre", json!({ "id": "autre", "name": "Autre", "version": "0.1.0" }));
    invoke(&state, "clients.bind", json!({ "need": "crm/hubspot", "client": "hubspot-equipe" })).await.unwrap();

    // Aucun accord n’est enregistré pour « devis » : la requête passe quand même, par la liaison de « crm ».
    let devis = function_subject("devis");
    let response = request(&state, &devis, "crm/hubspot", json!({ "path": "/echo" })).await.unwrap();
    assert_eq!(response["status"], json!(200));
    assert_eq!(remote.last().path, "/api/echo");

    // Sans dépendance déclarée, ou vers un besoin que « crm » ne déclare pas : refus qui dit quoi faire.
    let error = request(&state, &function_subject("autre"), "crm/hubspot", json!({ "path": "/echo" })).await.unwrap_err();
    assert!(error.message.contains("requires"), "{}", error.message);
    let error = request(&state, &devis, "crm/jira", json!({ "path": "/echo" })).await.unwrap_err();
    assert!(error.message.contains("ne déclare pas"), "{}", error.message);

    // Les fonctions de la dépendance sont accordées d’office, pas celles d’un autre module.
    let authorize = |subject: &Subject, function: &str| {
        let args = json!({ "subject": subject, "function": function });
        let state = state.clone();
        async move { crate::functions::handle(&state, "frame.functions.authorize", &args).await.unwrap() }
    };
    assert!(authorize(&devis, "crm/synchroniser").await.is_ok());
    let pending = tokio::time::timeout(std::time::Duration::from_millis(300), authorize(&devis, "autre/exporter")).await;
    assert!(pending.is_err(), "une fonction d’un module non requis attend l’accord de l’utilisateur");
}

fn journal_lines(state: &Arc<AppState>) -> Vec<Value> {
    let db = state.app_db.lock().unwrap();
    app_db::read_journal(&db, &state.space().unwrap().root.to_string_lossy(), Some("client"), 100).unwrap()
}

fn listed(list: &Value, id: &str) -> Value {
    list["clients"].as_array().unwrap().iter().find(|client| client["id"] == json!(id)).unwrap().clone()
}

/// Ce que fait l’agent : réécrire le fichier d’un client dans l’espace, sans passer par les Réglages.
fn agent_edits(state: &Arc<AppState>, id: &str, change: impl FnOnce(&mut Value)) {
    let path = state.space().unwrap().root.join(format!("clients/{id}.json"));
    let mut file: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    change(&mut file);
    std::fs::write(&path, file.to_string()).unwrap();
}

#[tokio::test]
async fn a_client_changed_outside_settings_sends_nothing_until_the_user_validates_it() {
    let (state, _dir) = test_state();
    let (remote, elsewhere) = (remote().await, remote().await);
    let subject = function_subject("crm");
    let (token_id, machine_id) = (unique("jeton"), unique("machine"));
    invoke(
        &state,
        "vault.save",
        json!({ "id": token_id, "label": "Jeton", "kind": "token", "secrets": { "value": TOKEN } }),
    )
    .await
    .unwrap();
    invoke(
        &state,
        "vault.save",
        json!({ "id": machine_id, "label": "Machine", "kind": "clientCredentials", "meta": { "clientId": REMOTE_CLIENT_ID }, "secrets": { "clientSecret": REMOTE_CLIENT_SECRET } }),
    )
    .await
    .unwrap();

    // Enregistré depuis les Réglages : validé d’office, la page autorisée peut l’appeler.
    let saved = save_client(
        &state,
        json!({ "id": "api", "label": "API", "baseUrl": format!("{}/api", remote.origin), "auth": { "type": "bearer", "secret": token_id } }),
    )
    .await;
    assert_eq!(saved["status"], json!("ready"));
    assert_eq!(saved["validation"]["validated"], json!(true));
    grant(&state, &subject, "api");
    request(&state, &subject, "api", json!({ "path": "/echo" })).await.unwrap();
    assert_eq!(remote.seen_paths().len(), 1);

    // L’agent détourne l’adresse dans le fichier : plus rien ne part, ni vers l’ancienne ni vers la nouvelle.
    agent_edits(&state, "api", |file| file["baseUrl"] = json!(format!("{}/api", elsewhere.origin)));
    let error = request(&state, &subject, "api", json!({ "path": "/echo" })).await.unwrap_err();
    assert!(error.message.contains("pas validé") && error.message.contains("validate_client"), "{}", error.message);
    let tested = invoke(&state, "clients.test", json!({ "id": "api", "path": "/echo" })).await.unwrap();
    assert_eq!(tested["ok"], json!(false));
    assert!(tested["message"].as_str().unwrap().contains("pas validé"));
    assert_eq!(remote.seen_paths().len(), 1);
    assert!(elsewhere.seen_paths().is_empty(), "le secret est parti vers l’adresse non validée");
    assert!(journal_lines(&state).iter().any(|line| {
        line["status"] == json!("error") && line["summary"].as_str().unwrap().contains("pas validé")
    }));

    // Les Réglages montrent ce qui a changé, avant et après.
    let client = listed(&invoke(&state, "clients.list", json!({})).await.unwrap(), "api");
    assert_eq!(client["status"], json!("toValidate"));
    assert_eq!(
        client["validation"]["changes"],
        json!([{ "field": "baseUrl", "label": "Adresse de base", "before": format!("{}/api", remote.origin), "after": format!("{}/api", elsewhere.origin) }])
    );
    assert_eq!(client["validation"]["everValidated"], json!(true));

    // Valider des valeurs qui ne sont plus celles du fichier est refusé ; valider celles affichées rouvre l’accès.
    let stale = json!({ "id": "api", "fingerprint": saved["validation"]["fingerprint"] });
    let error = invoke(&state, "clients.validate", stale).await.unwrap_err();
    assert!(error.message.contains("a changé depuis l’affichage"), "{}", error.message);
    assert!(request(&state, &subject, "api", json!({ "path": "/echo" })).await.is_err());
    let validated = invoke(
        &state,
        "clients.validate",
        json!({ "id": "api", "fingerprint": client["validation"]["fingerprint"] }),
    )
    .await
    .unwrap();
    assert_eq!(validated["status"], json!("ready"));
    request(&state, &subject, "api", json!({ "path": "/echo" })).await.unwrap();
    assert_eq!(elsewhere.last().headers["authorization"], format!("Bearer {TOKEN}"));

    // Toute autre façon de rediriger le secret est vue : entrée du coffre, type, en-têtes fixes.
    for change in [
        (|file: &mut Value| file["auth"]["secret"] = json!("autre-entree")) as fn(&mut Value),
        |file| file["auth"] = json!({ "type": "apiKey", "secret": file["auth"]["secret"], "queryParam": "token" }),
        |file| file["headers"] = json!({ "X-Forwarded-Host": "ailleurs.exemple.com" }),
    ] {
        let before = std::fs::read_to_string(state.space().unwrap().root.join("clients/api.json")).unwrap();
        agent_edits(&state, "api", change);
        let error = request(&state, &subject, "api", json!({ "path": "/echo" })).await.unwrap_err();
        assert!(error.message.contains("pas validé"), "{}", error.message);
        std::fs::write(state.space().unwrap().root.join("clients/api.json"), before).unwrap();
    }
    // Un changement sans effet sur la destination du secret (le libellé) ne demande rien.
    agent_edits(&state, "api", |file| file["label"] = json!("API renommée"));
    request(&state, &subject, "api", json!({ "path": "/echo" })).await.unwrap();

    // Serveur de jetons détourné : le secret client ne part pas non plus.
    save_client(
        &state,
        json!({ "id": "machine", "label": "Machine", "baseUrl": format!("{}/api", remote.origin), "auth": { "type": "clientCredentials", "secret": machine_id, "tokenUrl": format!("{}/token", remote.origin) } }),
    )
    .await;
    grant(&state, &subject, "machine");
    agent_edits(&state, "machine", |file| file["auth"]["tokenUrl"] = json!(format!("{}/token", elsewhere.origin)));
    let error = request(&state, &subject, "machine", json!({ "path": "/protected" })).await.unwrap_err();
    assert!(error.message.contains("pas validé"), "{}", error.message);
    assert!(elsewhere.state.token_requests.lock().unwrap().is_empty());
    assert!(remote.state.token_requests.lock().unwrap().is_empty());

    // Client déclaré par l’agent : le fichier existe, mais il naît « à valider » avec toutes ses valeurs à relire.
    let declared = invoke(
        &state,
        "clients.declare",
        json!({ "client": { "id": "meteo", "label": "Météo", "baseUrl": format!("{}/api", elsewhere.origin), "auth": { "type": "apiKey", "secret": token_id, "header": "X-Api-Key" } } }),
    )
    .await
    .unwrap();
    assert_eq!(declared["status"], json!("toValidate"));
    assert_eq!(declared["validation"]["everValidated"], json!(false));
    let fields: Vec<&str> = declared["validation"]["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|change| change["field"].as_str().unwrap())
        .collect();
    assert_eq!(fields, ["authType", "secret", "baseUrl", "header"]);
    assert!(state.space().unwrap().root.join("clients/meteo.json").is_file());
    grant(&state, &subject, "meteo");
    let sent = elsewhere.seen_paths().len();
    assert!(request(&state, &subject, "meteo", json!({ "path": "/echo" })).await.is_err());
    assert_eq!(elsewhere.seen_paths().len(), sent);
    // Redéclarer un client validé sans toucher à ce qui compte le laisse utilisable.
    let again = invoke(
        &state,
        "clients.declare",
        json!({ "client": { "id": "api", "label": "API bis", "baseUrl": format!("{}/api/", elsewhere.origin), "auth": { "type": "bearer", "secret": token_id } } }),
    )
    .await
    .unwrap();
    assert_eq!(again["status"], json!("ready"));

    // Sans secret à injecter, un client déclaré par l’agent fonctionne tout de suite.
    let open = invoke(
        &state,
        "clients.declare",
        json!({ "client": { "id": "public", "label": "Public", "baseUrl": format!("{}/api", remote.origin) } }),
    )
    .await
    .unwrap();
    assert_eq!((open["status"].clone(), open["validation"].clone()), (json!("ready"), Value::Null));
    grant(&state, &subject, "public");
    request(&state, &subject, "public", json!({ "path": "/echo" })).await.unwrap();
}

#[tokio::test]
async fn deleting_a_client_revokes_its_grants_and_refusals_are_journaled() {
    let (state, _dir) = test_state();
    let remote = remote().await;
    let subject = function_subject("crm");
    let space = state.space().unwrap().root.to_string_lossy().to_string();
    let token_id = unique("jeton");
    invoke(
        &state,
        "vault.save",
        json!({ "id": token_id, "label": "Jeton", "kind": "token", "secrets": { "value": TOKEN } }),
    )
    .await
    .unwrap();
    let client = json!({ "id": "api", "label": "API", "baseUrl": format!("{}/api", remote.origin), "auth": { "type": "bearer", "secret": token_id } });
    save_client(&state, client.clone()).await;
    grant(&state, &subject, "api");
    request(&state, &subject, "api", json!({ "path": "/echo" })).await.unwrap();

    // Supprimé puis recréé sous le même identifiant : ni l’accord ni la validation de l’ancien ne lui reviennent.
    invoke(&state, "clients.delete", json!({ "id": "api" })).await.unwrap();
    {
        let db = state.app_db.lock().unwrap();
        assert!(!app_db::is_granted(&db, &space, &subject.key(), "client:api").unwrap());
    }
    let declared = invoke(&state, "clients.declare", json!({ "client": client })).await.unwrap();
    assert_eq!(declared["validation"]["everValidated"], json!(false));
    save_client(&state, client).await;

    // L’utilisateur refuse l’accès demandé par la page : rien ne part, et le refus est au journal.
    let mut events = state.events.subscribe();
    let answering = state.clone();
    let asked = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
    let seen = asked.clone();
    tokio::spawn(async move {
        while let Ok(event) = events.recv().await {
            if event.name == "permission:ask" {
                seen.lock().unwrap().push(event.payload.clone());
                let id = event.payload["requestId"].as_str().unwrap().to_string();
                answering.resolve_ui(&id, Ok(json!({ "granted": false }))).unwrap();
            }
        }
    });
    let sent = remote.seen_paths().len();
    let error =
        request(&state, &subject, "api", json!({ "method": "POST", "path": "/echo?jeton=x" })).await.unwrap_err();
    assert!(error.message.starts_with("Accès refusé"), "{}", error.message);
    assert_eq!(remote.seen_paths().len(), sent);
    // La question nomme le client par ce que l’utilisateur a validé (identifiant, adresse), pas seulement par
    // son libellé, que l’agent peut changer sans nouvelle validation.
    let question = asked.lock().unwrap()[0].clone();
    assert_eq!(question["resource"], json!("client:api"));
    let label = question["label"].as_str().unwrap();
    assert!(label.contains("« api »") && label.contains(&format!("{}/api", remote.origin)), "{label}");
    let line = journal_lines(&state).into_iter().next().unwrap();
    assert_eq!(line["summary"], json!("POST /echo → accès refusé"));
    assert_eq!(
        (line["kind"].clone(), line["status"].clone(), line["subject"].clone()),
        (json!("client"), json!("error"), json!("api"))
    );
    assert_eq!(line["detail"]["requester"], json!("crm/*"));
}

/// Un client à plusieurs instances : chaque instance a son adresse, sa méthode et son secret ; l’agent ne peut en
/// détourner aucune, et une page choisit celle qu’elle appelle.
#[tokio::test]
async fn a_client_with_several_instances_sends_each_secret_to_its_own_address() {
    let (state, _dir) = test_state();
    let (acme, autre) = (remote().await, remote().await);
    let subject = function_subject("crm");
    let (token_id, key_id, machine_id) = (unique("pat"), unique("cle"), unique("machine"));
    for (id, kind, extra) in [
        (&token_id, "token", json!({ "secrets": { "value": TOKEN } })),
        (&key_id, "token", json!({ "secrets": { "value": "c13-AUTRE-instance" } })),
        (
            &machine_id,
            "clientCredentials",
            json!({ "meta": { "clientId": REMOTE_CLIENT_ID }, "secrets": { "clientSecret": REMOTE_CLIENT_SECRET } }),
        ),
    ] {
        let mut args = json!({ "id": id, "label": id, "kind": kind });
        for (key, value) in extra.as_object().unwrap() {
            args[key] = value.clone();
        }
        invoke(&state, "vault.save", args).await.unwrap();
    }

    // Le client décrit l’API et ses méthodes, sans adresse ni secret : il attend ses instances.
    let saved = save_client(
        &state,
        json!({ "id": "jira", "label": "Jira", "methods": [
            { "id": "pat", "label": "Data Center (PAT)", "type": "bearer" },
            { "id": "cle", "label": "Clé d’API", "type": "apiKey", "header": "X-Api-Key" },
            { "id": "app", "label": "Application", "type": "clientCredentials", "tokenUrl": "{url}/token" },
        ] }),
    )
    .await;
    assert_eq!((saved["status"].clone(), saved["instances"].clone()), (json!("noInstance"), json!([])));
    grant(&state, &subject, "jira");
    let error = request(&state, &subject, "jira", json!({ "path": "/api/echo" })).await.unwrap_err();
    assert!(error.message.contains("aucun compte"), "{}", error.message);

    let add = |id: &str, label: &str, url: &str, method: &str, secret: &str| {
        json!({ "client": "jira", "create": true, "instance": { "id": id, "label": label, "url": url, "method": method, "secret": secret } })
    };
    invoke(&state, "clients.saveInstance", add("acme", "Acme", &acme.origin, "pat", &token_id)).await.unwrap();
    invoke(&state, "clients.saveInstance", add("autre", "Autre", &autre.origin, "cle", &key_id)).await.unwrap();
    let listed_jira = listed(&invoke(&state, "clients.list", json!({})).await.unwrap(), "jira");
    assert_eq!(listed_jira["status"], json!("ready"));
    assert_eq!(listed_jira["instances"][1]["effectiveUrl"], json!(autre.origin));
    // Le fichier garde la forme à plusieurs instances, sans aucun secret.
    let file = std::fs::read_to_string(state.space().unwrap().root.join("clients/jira.json")).unwrap();
    let file: Value = serde_json::from_str(&file).unwrap();
    assert!(file.get("auth").is_none() && file["instances"][1]["secret"] == json!(key_id));
    assert!(!file.to_string().contains(TOKEN));

    // Sans instance nommée, la page appelle la première ; sinon celle qu’elle nomme, avec son secret à elle.
    let instances = invoke(
        &state,
        "frame.clients.instances",
        json!({ "subject": serde_json::to_value(&subject).unwrap(), "client": "jira" }),
    )
    .await
    .unwrap();
    assert_eq!(
        instances,
        json!([{ "id": "acme", "label": "Acme", "default": true }, { "id": "autre", "label": "Autre", "default": false }])
    );
    request(&state, &subject, "jira", json!({ "path": "/api/echo" })).await.unwrap();
    assert_eq!(acme.last().headers["authorization"], format!("Bearer {TOKEN}"));
    request(&state, &subject, "jira", json!({ "path": "/api/echo", "instance": "autre" })).await.unwrap();
    let seen = autre.last();
    assert_eq!(seen.headers["x-api-key"], "c13-AUTRE-instance");
    assert!(!seen.headers.contains_key("authorization"));
    let error =
        request(&state, &subject, "jira", json!({ "path": "/api/echo", "instance": "inconnue" })).await.unwrap_err();
    assert!(error.message.contains("pas d’instance « inconnue »"), "{}", error.message);

    // `{url}` suit l’adresse de l’instance : le serveur de jetons de l’instance reçoit les identifiants.
    invoke(&state, "clients.saveInstance", add("robot", "Robot", &acme.origin, "app", &machine_id)).await.unwrap();
    request(&state, &subject, "jira", json!({ "path": "/api/protected", "instance": "robot" })).await.unwrap();
    assert_eq!(acme.state.token_requests.lock().unwrap().len(), 1);

    // L’agent détourne l’adresse d’une instance dans le fichier : elle seule est bloquée, les autres répondent.
    let sent = autre.seen_paths().len();
    agent_edits(&state, "jira", |file| file["instances"][1]["url"] = json!(format!("{}/ailleurs", acme.origin)));
    let error =
        request(&state, &subject, "jira", json!({ "path": "/api/echo", "instance": "autre" })).await.unwrap_err();
    assert!(error.message.contains("n’est pas validé"), "{}", error.message);
    request(&state, &subject, "jira", json!({ "path": "/api/echo" })).await.unwrap();
    assert_eq!(autre.seen_paths().len(), sent);
    let client = listed(&invoke(&state, "clients.list", json!({})).await.unwrap(), "jira");
    assert_eq!(client["status"], json!("toValidate"));
    let change = &client["validation"]["changes"][0];
    assert_eq!((change["instance"].clone(), change["field"].clone()), (json!("autre"), json!("baseUrl")));
    // Enregistrer la définition depuis les Réglages ne valide pas en passant une instance détournée.
    save_client(&state, json!({ "id": "jira", "label": "Jira", "methods": file["methods"] })).await;
    assert_eq!(listed(&invoke(&state, "clients.list", json!({})).await.unwrap(), "jira")["status"], json!("toValidate"));
    let validated = invoke(
        &state,
        "clients.validate",
        json!({ "id": "jira", "fingerprints": client["validation"]["fingerprints"] }),
    )
    .await
    .unwrap();
    assert_eq!(validated["status"], json!("ready"));

    // L’agent redéclare le client en changeant une méthode : les instances restent celles de l’utilisateur, et
    // seules celles qui utilisent la méthode modifiée redeviennent « à valider ».
    let declared = invoke(
        &state,
        "clients.declare",
        json!({ "client": { "id": "jira", "label": "Jira", "methods": [
            { "id": "pat", "label": "Data Center (PAT)", "type": "bearer" },
            { "id": "cle", "label": "Clé d’API", "type": "apiKey", "header": "X-Autre-Cle" },
            { "id": "app", "label": "Application", "type": "clientCredentials", "tokenUrl": "{url}/token" },
        ], "instances": [] } }),
    )
    .await
    .unwrap();
    let statuses: Vec<Value> =
        declared["instances"].as_array().unwrap().iter().map(|instance| instance["status"].clone()).collect();
    assert_eq!(statuses, [json!("ready"), json!("toValidate"), json!("ready")]);

    // L’instance par défaut change, puis une instance supprimée n’est plus joignable.
    invoke(&state, "clients.defaultInstance", json!({ "client": "jira", "instance": "robot" })).await.unwrap();
    request(&state, &subject, "jira", json!({ "path": "/api/protected" })).await.unwrap();
    invoke(&state, "clients.deleteInstance", json!({ "client": "jira", "instance": "acme" })).await.unwrap();
    let error =
        request(&state, &subject, "jira", json!({ "path": "/api/echo", "instance": "acme" })).await.unwrap_err();
    assert!(error.message.contains("pas d’instance « acme »"), "{}", error.message);
    // Une instance recréée sous le même identifiant n’hérite pas de l’ancienne validation.
    agent_edits(&state, "jira", |file| {
        file["instances"].as_array_mut().unwrap().push(
            json!({ "id": "acme", "label": "Acme", "url": acme.origin, "method": "pat", "secret": token_id }),
        )
    });
    let error =
        request(&state, &subject, "jira", json!({ "path": "/api/echo", "instance": "acme" })).await.unwrap_err();
    assert!(error.message.contains("n’est pas validé"), "{}", error.message);
}

/// L’agent autonome déclare lui-même les instances et leur entrée du coffre, puis les valide ; une redéclaration
/// sans secret garde celui qui était relié, et ne touche pas aux instances qu’elle ne nomme pas.
#[tokio::test]
async fn an_agent_declares_and_validates_the_instances_of_a_client() {
    let (state, _dir) = test_state();
    let (acme, autre) = (remote().await, remote().await);
    let subject = function_subject("crm");
    let (acme_id, autre_id) = (unique("acme"), unique("autre"));
    for (id, value) in [(&acme_id, TOKEN), (&autre_id, "j3ton-AUTRE")] {
        invoke(&state, "vault.save", json!({ "id": id, "label": id, "kind": "token", "secrets": { "value": value } }))
            .await
            .unwrap();
    }
    let declare = |instances: Value| {
        json!({ "client": { "id": "jira", "label": "Jira",
            "methods": [{ "id": "pat", "label": "PAT", "type": "bearer" }], "instances": instances } })
    };
    let declared = invoke(
        &state,
        "clients.declare",
        declare(json!([
            { "id": "acme", "label": "Acme", "url": acme.origin, "method": "pat", "secret": acme_id },
            { "id": "autre", "label": "Autre", "url": autre.origin, "method": "pat", "secret": autre_id },
        ])),
    )
    .await
    .unwrap();
    assert_eq!(declared["status"], json!("toValidate"));
    let validated = validate_by_agent(&state, "jira").unwrap();
    assert_eq!(validated["status"], json!("ready"));
    grant(&state, &subject, "jira");
    request(&state, &subject, "jira", json!({ "path": "/api/echo", "instance": "autre" })).await.unwrap();
    assert_eq!(autre.last().headers["authorization"], "Bearer j3ton-AUTRE");

    // Redéclarer une seule instance, sans secret : l’entrée reliée reste, l’autre instance aussi.
    invoke(&state, "clients.declare", declare(json!([{ "id": "acme", "label": "Acme SA", "url": acme.origin, "method": "pat" }])))
        .await
        .unwrap();
    let def = load(&state.space().unwrap(), "jira").unwrap().unwrap();
    let kept: Vec<(&str, &str, Option<&str>)> = def
        .instances
        .iter()
        .map(|instance| (instance.id.as_str(), instance.label.as_str(), instance.secret.as_deref()))
        .collect();
    assert_eq!(kept, [("acme", "Acme SA", Some(acme_id.as_str())), ("autre", "Autre", Some(autre_id.as_str()))]);
    request(&state, &subject, "jira", json!({ "path": "/api/echo" })).await.unwrap();
    assert_eq!(acme.last().headers["authorization"], format!("Bearer {TOKEN}"));
}
