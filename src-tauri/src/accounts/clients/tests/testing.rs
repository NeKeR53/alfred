//! Outils des tests de parcours : un espace jetable, et un serveur local qui joue le service distant et son
//! serveur de jetons.

use std::sync::Arc;
use serde_json::{json, Value};
use base64::Engine;
use crate::accounts::permissions::Subject;
use crate::kernel::app_db;
use crate::kernel::error::AppResult;
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

use axum::extract::State;
use axum::http::{HeaderMap as AxumHeaders, Method as AxumMethod, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use sha2::{Digest, Sha256};

use crate::accounts::clients::*;
use crate::kernel::state::ServerInfo;

/// Le trousseau des tests est commun à tout le processus : chaque test prend des identifiants à lui.
pub fn unique(name: &str) -> String {
    format!("{name}-{}", &uuid::Uuid::new_v4().simple().to_string()[..8])
}

pub fn test_state() -> (Arc<AppState>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(&dir.path().join("alfred")).unwrap();
    let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
    state.set_space(Some(space));
    (state, dir)
}

pub async fn invoke(state: &Arc<AppState>, command: &str, args: Value) -> AppResult<Value> {
    crate::entry::dispatch::dispatch(state.clone(), command, args).await
}

pub fn page_subject(module: &str) -> Subject {
    Subject { kind: "page".to_string(), module: module.to_string(), reference: format!("{module}/accueil"), instance: None, ..Default::default() }
}

/// Les fonctions du module : seules à joindre ses clients.
pub fn function_subject(module: &str) -> Subject {
    Subject { kind: "function".to_string(), module: module.to_string(), reference: format!("{module}/*"), instance: None, ..Default::default() }
}

/// L’accord passe normalement par une question à l’interface ; les tests l’accordent d’avance.
pub fn grant(state: &Arc<AppState>, subject: &Subject, client: &str) {
    let space = state.space().unwrap().root.to_string_lossy().to_string();
    let db = state.app_db.lock().unwrap();
    app_db::grant(&db, &space, &subject.key(), &format!("client:{client}")).unwrap();
}

pub async fn request(state: &Arc<AppState>, subject: &Subject, client: &str, call: Value) -> AppResult<Value> {
    let mut args = call;
    args["subject"] = serde_json::to_value(subject).unwrap();
    args["client"] = json!(client);
    invoke(state, "frame.clients.request", args).await
}

/// Démarre les routes locales d’Alfred (retour OAuth) et déclare leur port, comme le fait `server::start`.
pub async fn local_server(state: &Arc<AppState>) -> u16 {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let _ = state.server.set(ServerInfo { port });
    let router = routes().with_state(state.clone());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    port
}

#[derive(Debug, Clone)]
pub struct Seen {
    pub method: String,
    pub path: String,
    pub query: String,
    pub headers: HashMap<String, String>,
    pub body: String,
}

#[derive(Default)]
pub struct RemoteState {
    /// Requêtes reçues par le service (hors serveur de jetons).
    pub seen: Mutex<Vec<Seen>>,
    /// Formulaires reçus par le serveur de jetons.
    pub token_requests: Mutex<Vec<HashMap<String, String>>>,
    pub valid_tokens: Mutex<HashSet<String>>,
    pub refresh_tokens: Mutex<HashSet<String>>,
    /// Codes d’autorisation délivrés → défi PKCE annoncé à l’autorisation.
    pub codes: Mutex<HashMap<String, String>>,
    pub issued: AtomicUsize,
    /// Le serveur de jetons n’accepte l’application que par l’en-tête Basic.
    pub basic_only: AtomicBool,
    /// Lectures reçues par `/api/lent`, qui répond après 150 ms.
    pub slow_reads: AtomicUsize,
}

pub const REMOTE_CLIENT_ID: &str = "alfred-app";
pub const REMOTE_CLIENT_SECRET: &str = "cl13nt-s3cr3t-ZZZ";

pub struct Remote {
    pub origin: String,
    pub state: Arc<RemoteState>,
}

impl Remote {
    pub fn last(&self) -> Seen {
        self.state.seen.lock().unwrap().last().cloned().expect("aucune requête reçue")
    }

    pub fn seen_paths(&self) -> Vec<String> {
        self.state.seen.lock().unwrap().iter().map(|seen| seen.path.clone()).collect()
    }

    pub fn token_grants(&self) -> Vec<String> {
        self.state.token_requests.lock().unwrap().iter().map(|form| form["grant_type"].clone()).collect()
    }

    pub fn revoke_access_tokens(&self) {
        self.state.valid_tokens.lock().unwrap().clear();
    }
}

fn record(remote: &RemoteState, method: &AxumMethod, uri: &Uri, headers: &AxumHeaders, body: &str) -> Seen {
    let seen = Seen {
        method: method.to_string(),
        path: uri.path().to_string(),
        query: uri.query().unwrap_or_default().to_string(),
        headers: headers
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_str().unwrap_or_default().to_string()))
            .collect(),
        body: body.to_string(),
    };
    remote.seen.lock().unwrap().push(seen.clone());
    seen
}

/// Renvoie la requête reçue, authentification comprise : sert aussi à vérifier qu’Alfred masque cet écho.
async fn echo(
    State(remote): State<Arc<RemoteState>>,
    method: AxumMethod,
    uri: Uri,
    headers: AxumHeaders,
    body: String,
) -> Response {
    let seen = record(&remote, &method, &uri, &headers, &body);
    let mut response = Json(json!({
        "method": seen.method, "path": seen.path, "query": seen.query, "headers": seen.headers, "body": seen.body,
    }))
    .into_response();
    if let Some(authorization) = headers.get("authorization") {
        response.headers_mut().insert("x-echo-authorization", authorization.clone());
    }
    response.headers_mut().insert("set-cookie", "session=abc".parse().unwrap());
    response
}

async fn protected(
    State(remote): State<Arc<RemoteState>>,
    method: AxumMethod,
    uri: Uri,
    headers: AxumHeaders,
) -> Response {
    let seen = record(&remote, &method, &uri, &headers, "");
    let token =
        seen.headers.get("authorization").and_then(|value| value.strip_prefix("Bearer ")).unwrap_or_default();
    if remote.valid_tokens.lock().unwrap().contains(token) {
        Json(json!({ "user": "alice" })).into_response()
    } else {
        (StatusCode::UNAUTHORIZED, Json(json!({ "error": "invalid_token" }))).into_response()
    }
}

async fn token(State(remote): State<Arc<RemoteState>>, headers: AxumHeaders, body: String) -> Response {
    let mut form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes()).into_owned().collect();
    // Authentification Basic : identifiant et secret encodés comme un formulaire, puis en Base64.
    let basic = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok()?.strip_prefix("Basic ").map(str::to_string))
        .and_then(|encoded| base64::engine::general_purpose::STANDARD.decode(encoded).ok())
        .and_then(|bytes| String::from_utf8(bytes).ok());
    let in_body = form.contains_key("client_secret");
    if let Some((id, secret)) = basic.as_deref().and_then(|pair| pair.split_once(':')) {
        let decode =
            |text: &str| url::form_urlencoded::parse(format!("v={text}").as_bytes()).next().unwrap().1.into_owned();
        form.insert("client_id".to_string(), decode(id));
        form.insert("client_secret".to_string(), decode(secret));
    }
    form.insert("_auth".to_string(), if basic.is_some() { "basic" } else { "body" }.to_string());
    remote.token_requests.lock().unwrap().push(form.clone());
    if remote.basic_only.load(Ordering::SeqCst) && in_body {
        let refused = json!({ "error": "invalid_client", "error_description": "Authentification Basic exigée" });
        return (StatusCode::UNAUTHORIZED, Json(refused)).into_response();
    }
    let field = |name: &str| form.get(name).map(String::as_str).unwrap_or_default();
    let refuse = |error: &str, description: &str| {
        (StatusCode::BAD_REQUEST, Json(json!({ "error": error, "error_description": description }))).into_response()
    };
    if field("client_id") != REMOTE_CLIENT_ID {
        return refuse("invalid_client", "Application inconnue");
    }
    let with_refresh = match field("grant_type") {
        "client_credentials" => {
            if field("client_secret") != REMOTE_CLIENT_SECRET {
                return refuse("invalid_client", "Secret client refusé");
            }
            false
        }
        "authorization_code" => {
            let Some(challenge) = remote.codes.lock().unwrap().remove(field("code")) else {
                return refuse("invalid_grant", "Code inconnu ou déjà utilisé");
            };
            let digest = Sha256::digest(field("code_verifier").as_bytes());
            let expected = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest);
            if expected != challenge || !field("redirect_uri").ends_with("/oauth/callback") {
                return refuse("invalid_grant", "Vérification PKCE refusée");
            }
            true
        }
        "refresh_token" => {
            if !remote.refresh_tokens.lock().unwrap().remove(field("refresh_token")) {
                return refuse("invalid_grant", "Jeton de rafraîchissement refusé");
            }
            true
        }
        _ => return refuse("unsupported_grant_type", "Type de demande inconnu"),
    };
    let number = remote.issued.fetch_add(1, Ordering::SeqCst) + 1;
    let access = format!("acc3ss-t0k3n-{number}");
    remote.valid_tokens.lock().unwrap().insert(access.clone());
    let mut tokens = json!({ "access_token": access, "token_type": "Bearer", "expires_in": 3600 });
    if with_refresh {
        let refresh = format!("r3fr3sh-t0k3n-{number}");
        remote.refresh_tokens.lock().unwrap().insert(refresh.clone());
        tokens["refresh_token"] = json!(refresh);
    }
    Json(tokens).into_response()
}

/// Service distant sur `http://127.0.0.1:<port>` : l’API sous `/api`, le serveur de jetons sur `/token`, et
/// `/prive` hors de l’adresse de base des clients.
pub async fn remote() -> Remote {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let state = Arc::new(RemoteState::default());
    let elsewhere = format!("http://localhost:{port}/api/echo");
    let router = Router::new()
        .route("/api/echo", any(echo))
        .route("/api/echo/{*rest}", any(echo))
        .route("/prive", any(echo))
        .route("/api/protected", get(protected))
        .route("/api/texte", get(|| async { "bonjour" }))
        .route(
            "/api/lent",
            get(|axum::extract::State(remote): axum::extract::State<Arc<RemoteState>>| async move {
                remote.slow_reads.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                axum::Json(json!({ "tickets": ["ALF-1"] }))
            }),
        )
        .route("/api/enorme", get(|| async { vec![b'x'; MAX_BODY + 1] }))
        .route(
            "/api/vers-la-meme-origine",
            get(|| async { (StatusCode::FOUND, [("location", "/api/echo?suivi=oui")]) }),
        )
        .route(
            "/api/vers-ailleurs",
            get(move || {
                let elsewhere = elsewhere.clone();
                async move { (StatusCode::FOUND, [("location", elsewhere)]) }
            }),
        )
        .route("/token", post(token))
        .with_state(state.clone());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    Remote { origin: format!("http://127.0.0.1:{port}"), state }
}

/// Vérifie qu’aucun des secrets ne figure dans ce qu’une commande a renvoyé.
pub fn assert_no_leak(what: &str, text: &str, secrets: &[&str]) {
    for secret in secrets {
        assert!(!text.contains(secret), "{what} : le secret « {secret} » a fui dans « {text} »");
    }
}
