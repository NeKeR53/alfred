//! Pont du SDK pour les fonctions en script (bash, PowerShell, Python). Une page passe par le cadre isolé ; un script
//! est un processus : Alfred lui donne une adresse locale (`ALFRED_SDK_URL`) et un jeton à usage unique
//! (`ALFRED_SDK_TOKEN`), valable le temps de cet appel. Chaque requête `POST <adresse>/<méthode>` (corps JSON) est
//! traitée comme celle d’une fonction TypeScript du même module : mêmes commandes, mêmes champs, même cloisonnement.

use std::sync::Arc;

use axum::http::{header, HeaderMap, StatusCode};
use serde_json::{json, Map, Value};

use crate::kernel::error::{AppError, AppResult};
use crate::accounts::api::Subject;
use crate::functions::sdk_grants::holder_of;
use crate::kernel::state::AppState;

type Shared = Arc<AppState>;

/// Méthodes ouvertes aux scripts : la commande qui les traite et les seuls champs transmis (comme le pont des
/// cadres, `src/shell/frameBridge.ts`). Ce qui demande un geste de l’utilisateur (choisir un fichier ou un dossier,
/// l’ouvrir, l’enregistrer ailleurs) n’y est pas.
const METHODS: &[(&str, &str, &[&str])] = &[
    ("db.query", "frame.db.query", &["sql", "params"]),
    ("db.execute", "frame.db.execute", &["sql", "params"]),
    ("files.save", "frame.files.save", &["name", "data", "text", "mime"]),
    ("files.list", "frame.files.list", &["prefix", "limit"]),
    ("files.get", "frame.files.get", &["id"]),
    ("files.read", "frame.files.read", &["id"]),
    ("files.readText", "frame.files.readText", &["id"]),
    ("files.remove", "frame.files.remove", &["id"]),
    ("documents.pdf", "frame.documents.pdf", &["name", "title", "blocks"]),
    ("documents.csv", "frame.documents.csv", &["name", "columns", "rows", "separator"]),
    ("documents.xlsx", "frame.documents.xlsx", &["name", "sheets"]),
    ("documents.docx", "frame.documents.docx", &["name", "title", "blocks"]),
    ("documents.pptx", "frame.documents.pptx", &["name", "title", "slides"]),
    ("documents.extractText", "frame.documents.extractText", &["id"]),
    ("documents.ocr", "frame.documents.ocr", &["id"]),
    ("vision.describe", "frame.vision.describe", &["id"]),
    ("vision.ask", "frame.vision.ask", &["id", "question"]),
    ("vision.status", "frame.vision.status", &[]),
    ("voice.transcribe", "frame.voice.transcribe", &["id"]),
    ("voice.cancelTranscription", "frame.voice.transcribe.cancel", &["id"]),
    ("meetings.list", "frame.meetings.list", &[]),
    ("meetings.get", "frame.meetings.get", &["id"]),
    ("meetings.search", "frame.meetings.search", &["text", "limit"]),
    ("meetings.recording", "frame.meetings.recording", &[]),
    ("meetings.start", "frame.meetings.start", &["title", "participants", "people"]),
    ("meetings.stop", "frame.meetings.stop", &[]),
    ("meetings.import", "frame.meetings.import", &["file", "title"]),
    ("meetings.rename", "frame.meetings.rename", &["id", "title"]),
    ("meetings.remove", "frame.meetings.remove", &["id"]),
    ("meetings.diarize", "frame.meetings.diarize", &["id"]),
    ("meetings.followup", "frame.meetings.followup", &["id"]),
    ("meetings.setParticipants", "frame.meetings.setParticipants", &["id", "count"]),
    ("meetings.setPeople", "frame.meetings.setPeople", &["id", "people"]),
    ("meetings.nameSpeaker", "frame.meetings.nameSpeaker", &["id", "speaker", "name", "remember"]),
    ("meetings.voices", "frame.meetings.voices", &[]),
    ("meetings.audio", "frame.meetings.audio", &["id", "startMs", "endMs"]),
    ("meetings.voiceSample", "frame.meetings.voiceSample", &["id", "speaker"]),
    ("meetings.forgetVoice", "frame.meetings.forgetVoice", &["voice"]),
    ("meetings.knownVoiceSample", "frame.meetings.knownVoiceSample", &["voice"]),
    ("meetings.renameVoice", "frame.meetings.renameVoice", &["voice", "name"]),
    ("meetings.setSummary", "frame.meetings.setSummary", &["id", "summary"]),
    ("meetings.export", "frame.meetings.export", &["id", "format"]),
    ("meetings.models", "frame.meetings.models", &[]),
    ("meetings.watch", "frame.meetings.watch", &["after", "wait"]),
    ("search.query", "frame.search.query", &["index", "text", "limit", "offset", "raw", "prefix"]),
    ("semantic.search", "frame.semantic.search", &["index", "text", "limit"]),
    ("semantic.status", "frame.semantic.status", &["index"]),
    ("ai.decide", "frame.ai.decide", &["text", "question", "type", "choices", "questions", "preset", "decision"]),
    ("ai.learnedDecisions", "frame.ai.learnedDecisions", &[]),
    ("history.list", "frame.history.list", &["table", "key", "limit"]),
    ("history.revert", "frame.history.revert", &["id"]),
    ("events.publish", "frame.events.publish", &["event", "payload", "occurrence"]),
    ("memory.note", "frame.memory.note", &["title", "text", "kind", "people", "project", "raw"]),
    ("memory.addFile", "frame.memory.addFile", &["name", "text", "file", "title", "people", "project"]),
    ("states.get", "frame.states.get", &["name", "key", "params", "instance"]),
    ("states.publish", "frame.states.publish", &["name", "key", "params", "instance", "value"]),
    ("states.subscribe", "frame.states.subscribe", &["name", "key", "params", "instance", "seconds"]),
    ("states.unsubscribe", "frame.states.unsubscribe", &["id"]),
    ("jobs.start", "frame.jobs.start", &["function", "input", "title"]),
    ("jobs.get", "frame.jobs.get", &["id"]),
    ("jobs.list", "frame.jobs.list", &["status", "limit"]),
    ("jobs.cancel", "frame.jobs.cancel", &["id"]),
    ("jobs.resume", "frame.jobs.resume", &["id"]),
    (
        "clients.request",
        "frame.clients.request",
        &[
            "client", "instance", "method", "path", "query", "headers", "body", "form", "multipart", "file",
            "responseType", "cache", "sealed",
        ],
    ),
    (
        "clients.download",
        "frame.clients.download",
        &[
            "client", "instance", "method", "path", "query", "headers", "body", "form", "multipart", "file", "name",
            "temporary", "maxSize",
        ],
    ),
    (
        "clients.stream",
        "frame.clients.stream",
        &["client", "instance", "method", "path", "query", "headers", "body", "form", "multipart", "file", "format"],
    ),
    ("clients.socket", "frame.clients.socket", &["client", "instance", "path", "query", "headers"]),
    ("channels.read", "frame.channels.read", &["channel", "after", "wait"]),
    ("channels.write", "frame.channels.write", &["channel", "text", "data"]),
    ("channels.close", "frame.channels.close", &["channel"]),
    ("channels.open", "frame.channels.open", &["name"]),
    ("channels.publish", "frame.channels.publish", &["channel", "text", "data"]),
    ("clients.instances", "frame.clients.instances", &["client"]),
    ("clients.params", "frame.clients.params", &["client", "instance"]),
    ("folders.list", "frame.folders.list", &[]),
    ("folders.get", "frame.folders.get", &["folder"]),
    ("folders.entries", "frame.folders.entries", &["folder", "path", "recursive", "glob"]),
    ("folders.stat", "frame.folders.stat", &["folder", "path"]),
    ("folders.readText", "frame.folders.readText", &["folder", "path"]),
    ("folders.readFile", "frame.folders.readFile", &["folder", "path"]),
    ("folders.writeText", "frame.folders.writeText", &["folder", "path", "text"]),
    ("folders.writeFile", "frame.folders.writeFile", &["folder", "path", "data"]),
    ("folders.mkdir", "frame.folders.mkdir", &["folder", "path"]),
    ("folders.remove", "frame.folders.remove", &["folder", "path"]),
    ("folders.rename", "frame.folders.rename", &["folder", "path", "to"]),
    ("git.repositories", "frame.git.repositories", &["folder"]),
    ("git.status", "frame.git.status", &["folder", "repo"]),
    ("git.branches", "frame.git.branches", &["folder", "repo"]),
    ("git.tags", "frame.git.tags", &["folder", "repo"]),
    ("git.log", "frame.git.log", &["folder", "repo", "ref", "file", "since", "limit"]),
    ("git.compare", "frame.git.compare", &["folder", "repo", "base", "head"]),
    ("git.diff", "frame.git.diff", &["folder", "repo", "from", "to", "file", "staged"]),
    ("git.show", "frame.git.show", &["folder", "repo", "ref", "file"]),
    ("git.fetch", "frame.git.fetch", &["folder", "repo", "remote"]),
    ("git.pull", "frame.git.pull", &["folder", "repo", "rebase"]),
    ("git.push", "frame.git.push", &["folder", "repo", "remote", "branch", "tag"]),
    ("git.commit", "frame.git.commit", &["folder", "repo", "message", "paths"]),
    ("git.switch", "frame.git.switch", &["folder", "repo", "branch", "create", "start"]),
    ("git.createTag", "frame.git.createTag", &["folder", "repo", "name", "ref", "message"]),
    ("git.clone", "frame.git.clone", &["folder", "url", "path"]),
    ("clients.clearCache", "frame.clients.clearCache", &["client"]),
    ("automations.trigger", "frame.automations.trigger", &["id", "event"]),
];

/// En-tête du module appelant, envoyé par le SDK Python (`ALFRED_MODULE`).
pub const MODULE_HEADER: &str = "x-alfred-module";

/// Traite une méthode pour le module du jeton.
pub async fn call(state: &Shared, subject: &Subject, method: &str, params: &Value) -> AppResult<Value> {
    if let Some(result) = crate::functions::sdk_messages::handle(state, subject, method, params) {
        return result;
    }
    if method == "functions.call" {
        let name = params.get("function").and_then(Value::as_str).unwrap_or_default();
        let reference = if name.contains('/') { name.to_string() } else { format!("{}/{name}", subject.module) };
        state.port::<dyn crate::kernel::contracts::app::Commands>().command(
            state,
            "frame.functions.authorize",
            json!({ "subject": subject, "function": reference }),
        )
        .await?;
        let input = params.get("input").cloned().unwrap_or(json!({}));
        return crate::functions::function_call::call_in(state, &reference, input, &subject.reference, subject.examples).await;
    }
    let Some((_, command, fields)) = METHODS.iter().find(|(name, _, _)| *name == method) else {
        return Err(AppError::new(format!("Méthode inconnue du pont des scripts : « {method} ».")));
    };
    let mut args = Map::new();
    if let Some(object) = params.as_object() {
        for field in fields.iter() {
            if let Some(value) = object.get(*field) {
                args.insert((*field).to_string(), value.clone());
            }
        }
    }
    args.insert("subject".into(), serde_json::to_value(subject)?);
    state.port::<dyn crate::kernel::contracts::app::Commands>().command(state, command, Value::Object(args)).await
}

pub use crate::functions::adapters::http::sdk_routes as routes;

/// Une requête du pont : l’appelant est reconnu à son jeton. Rend le statut et le corps de la réponse.
pub(super) async fn answer(state: &Shared, headers: &HeaderMap, method: &str, body: Option<Value>) -> (StatusCode, Value) {
    // Ni navigateur ni page web : un script local n’envoie pas d’origine.
    if headers.contains_key(header::ORIGIN) {
        return (StatusCode::FORBIDDEN, json!({ "error": { "message": "Pont réservé aux fonctions en script." } }));
    }
    // La CLI `alfred` d’un agent : le jeton est celui de sa conversation.
    if method == crate::kernel::contracts::app::BRIDGE_METHOD {
        let conversation = headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .and_then(|token| state.agent_tokens.lock().ok()?.get(token.trim()).cloned());
        let Some(conversation) = conversation else {
            return (StatusCode::UNAUTHORIZED, json!({ "error": { "message": "Jeton de conversation inconnu : la CLI `alfred` ne sert que dans une conversation d’Alfred ouverte." } }));
        };
        let body = body.unwrap_or(json!({}));
        return match state.port::<dyn crate::kernel::contracts::app::AlfredCli>().receive(state, &conversation, &body).await {
            Ok(value) => (StatusCode::OK, json!({ "ok": value })),
            Err(error) => (StatusCode::BAD_REQUEST, json!({ "error": error })),
        };
    }
    let Some((subject, pass)) = holder_of(&headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            json!({ "error": { "message": "Jeton absent ou expiré : le pont ne sert que pendant l’appel du script." } }),
        );
    };
    // Le SDK Python dit de quel module il croit venir : un jeton pris à un autre module est refusé.
    if let Some(claimed) = headers.get(MODULE_HEADER) {
        if claimed.to_str().ok() != Some(subject.module.as_str()) {
            return (
                StatusCode::FORBIDDEN,
                json!({ "error": { "message": "Ce jeton appartient à un autre module : chaque module a le sien." } }),
            );
        }
    }
    let params = body.unwrap_or(json!({}));
    match crate::kernel::listening_pass::within(pass, call(state, &subject, method, &params)).await {
        Ok(value) => (StatusCode::OK, json!({ "ok": value })),
        Err(error) => (StatusCode::BAD_REQUEST, json!({ "error": error })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::functions::sdk_grants::{grant, subject_of};

    /// De bout en bout : une fonction bash appelle le pont avec curl, écrit et lit les tables de son module, et ne
    /// peut ni lire celles d’un autre module ni réutiliser son jeton après coup.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_script_reaches_its_module_through_the_bridge() {
        use crate::space::{FunctionDecl, ModuleManifest, Space};
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let _ = state.server.set(crate::kernel::state::ServerInfo { port });
        let app = routes().with_state(state.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        for (id, sql) in [("notes", "CREATE TABLE notes_n (id INTEGER PRIMARY KEY, texte TEXT);"), ("banque", "CREATE TABLE banque_c (id INTEGER);")] {
            let mut manifest = ModuleManifest { id: id.into(), name: id.into(), ..Default::default() };
            manifest.functions.push(FunctionDecl { id: "f".into(), runtime: crate::functions::scripts::Runtime::Bash, ..Default::default() });
            space.write_module(&manifest).unwrap();
            std::fs::create_dir_all(space.module_dir(id).join("migrations")).unwrap();
            std::fs::write(space.module_dir(id).join("migrations/0001.sql"), sql).unwrap();
        }
        crate::space::space_db::apply_migrations(&space).unwrap();
        let script = r#"api() { curl -s -X POST "$ALFRED_SDK_URL/$1" -H "Authorization: Bearer $ALFRED_SDK_TOKEN" -H 'Content-Type: application/json' -d "$2"; }
api db.execute '{"sql":"INSERT INTO notes_n (texte) VALUES (?)","params":["depuis bash"]}' >/dev/null
lu=$(api db.query '{"sql":"SELECT texte FROM notes_n"}')
interdit=$(api db.query '{"sql":"SELECT * FROM banque_c"}')
echo "$ALFRED_SDK_TOKEN" > jeton.txt
printf '{"lu":%s,"interdit":%s}
' "$lu" "$interdit"
"#;
        std::fs::create_dir_all(space.module_dir("notes").join("functions")).unwrap();
        std::fs::write(space.module_dir("notes").join("functions/f.sh"), script).unwrap();
        state.set_space(Some(space.clone()));

        let output = crate::functions::call(&state, "notes/f", json!({}), "test").await.unwrap();
        assert_eq!(output["lu"], json!({ "ok": [{ "texte": "depuis bash" }] }), "{output}");
        assert!(output["interdit"]["error"]["message"].as_str().unwrap().contains("notes_"), "{output}");

        // Le jeton ne vaut plus une fois le script terminé.
        let token = std::fs::read_to_string(space.module_dir("notes").join("jeton.txt")).unwrap();
        let late = reqwest::Client::new()
            .post(format!("http://127.0.0.1:{port}/sdk/db.query"))
            .bearer_auth(token.trim())
            .json(&json!({ "sql": "SELECT 1" }))
            .send()
            .await
            .unwrap();
        assert_eq!(late.status(), 401);
    }

    #[test]
    fn a_token_lives_only_as_long_as_its_call() {
        let grant = grant("notes", "importer", false);
        let mut headers = HeaderMap::new();
        headers.insert(header::AUTHORIZATION, format!("Bearer {}", grant.token).parse().unwrap());
        assert_eq!(subject_of(&headers).unwrap().reference, "notes/importer");
        drop(grant);
        assert!(subject_of(&headers).is_none());
    }
}
