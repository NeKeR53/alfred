//! Le transport vers un service compatible OpenAI : une requête, sa réponse, ou pourquoi elle n’est pas arrivée.

use std::sync::OnceLock;
use std::time::Duration;

use serde_json::Value;

/// Ce qu’une requête emporte.
pub(in crate::ai) enum Body {
    Empty,
    Json(Value),
    /// Un enregistrement WAV (champ `file`), et ses autres champs dans l’ordre.
    Audio { wav: Vec<u8>, fields: Vec<(&'static str, String)> },
}

pub(in crate::ai) struct Reply {
    pub status: u16,
    /// `401 Unauthorized`.
    pub status_text: String,
    pub content_type: Option<String>,
    pub body: Vec<u8>,
}

pub(in crate::ai) enum NetFailure {
    /// La clé ne s’écrit pas dans un en-tête.
    BadKey,
    BadAudio,
    Certificate,
    Timeout,
    /// Réponse interrompue ou mal formée.
    Cut,
    Unreachable,
}

/// Délais : un service lent ne bloque jamais Alfred au-delà.
fn limit(normal: Duration) -> Duration {
    if cfg!(test) {
        Duration::from_secs(2)
    } else {
        normal
    }
}

/// Délai de connexion : 10 s, ou 1 s pendant les tests, toujours sous `limit` de la requête la plus courte.
fn connect_limit() -> Duration {
    if cfg!(test) {
        Duration::from_secs(1)
    } else {
        Duration::from_secs(10)
    }
}

/// Client partagé : connexions gardées ouvertes, pas de redirection (la clé ne suit jamais vers un autre hôte).
fn http() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(format!("alfred/{}", env!("CARGO_PKG_VERSION")))
            .redirect(reqwest::redirect::Policy::none())
            // Le délai de connexion reste plus court que celui de toute requête : une connexion qui n’aboutit pas
            // (sous Windows, un port fermé n’est refusé qu’après plusieurs essais, vers 2 s) finit en échec de
            // connexion, « injoignable », et non en délai de requête dépassé, « ne répond pas ».
            .connect_timeout(connect_limit())
            .build()
            .unwrap_or_default()
    })
}

fn failure_of(failure: &reqwest::Error) -> NetFailure {
    if crate::ai::model_files::certificate_refused(failure) {
        return NetFailure::Certificate;
    }
    // Une connexion qui n’aboutit pas (refusée, ou sans réponse dans le délai) : le service est injoignable. Sous
    // Windows, un port fermé n’est refusé qu’après plusieurs essais, au-delà du délai de connexion.
    if failure.is_timeout() && !failure.is_connect() {
        return NetFailure::Timeout;
    }
    if failure.is_decode() || failure.is_body() {
        return NetFailure::Cut;
    }
    NetFailure::Unreachable
}

fn audio_form(wav: Vec<u8>, fields: Vec<(&'static str, String)>) -> Result<reqwest::multipart::Form, NetFailure> {
    let file = reqwest::multipart::Part::bytes(wav).file_name("audio.wav").mime_str("audio/wav").map_err(|_| NetFailure::BadAudio)?;
    Ok(fields.into_iter().fold(reqwest::multipart::Form::new().part("file", file), |form, (name, value)| form.text(name, value)))
}

/// `POST` avec un corps, `GET` sans.
pub(in crate::ai) async fn call(url: String, key: Option<&str>, timeout: Duration, body: Body) -> Result<Reply, NetFailure> {
    let method = if matches!(body, Body::Empty) { reqwest::Method::GET } else { reqwest::Method::POST };
    let mut request = http().request(method, url).timeout(limit(timeout));
    if let Some(key) = key {
        let value = reqwest::header::HeaderValue::from_str(&format!("Bearer {key}")).map_err(|_| NetFailure::BadKey)?;
        request = request.header(reqwest::header::AUTHORIZATION, value);
    }
    request = match body {
        Body::Empty => request,
        Body::Json(value) => request.json(&value),
        Body::Audio { wav, fields } => request.multipart(audio_form(wav, fields)?),
    };
    let response = request.send().await.map_err(|failure| failure_of(&failure))?;
    let status = response.status();
    let content_type = response.headers().get(reqwest::header::CONTENT_TYPE).and_then(|value| value.to_str().ok()).map(str::to_string);
    let body = response.bytes().await.map_err(|failure| failure_of(&failure))?.to_vec();
    Ok(Reply { status: status.as_u16(), status_text: status.to_string(), content_type, body })
}
