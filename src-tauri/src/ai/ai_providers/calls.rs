//! Les appels à un service compatible OpenAI : ce qui est demandé, comment la réponse se lit, et ce qui est dit d’un échec.

use std::time::Duration;

use base64::Engine as _;
use serde_json::{json, Value};

use crate::ai::adapters::service_http::{self, Body, NetFailure, Reply};
use crate::ai::api::{wav_bytes, Audio, Capability, ChatMessage, ChatOptions, Part, RemoteProvider, Segment, Transcript};
use crate::kernel::error::{AppError, AppResult};

pub(super) const TEST_TIMEOUT: Duration = Duration::from_secs(15);
pub(super) const EMBED_TIMEOUT: Duration = Duration::from_secs(60);
pub(super) const AUDIO_TIMEOUT: Duration = Duration::from_secs(180);
pub(super) const CHAT_TIMEOUT: Duration = Duration::from_secs(120);
pub(super) const SPEECH_TIMEOUT: Duration = Duration::from_secs(60);

/// Client partagé : connexions gardées ouvertes, pas de redirection (la clé ne suit jamais vers un autre hôte).
/// Retire la clé d’un texte venu du service, et le raccourcit.
pub(super) fn scrub(text: &str, remote: &RemoteProvider) -> String {
    let mut text = text.trim().to_string();
    if let Some(key) = remote.api_key.as_deref().filter(|key| key.len() >= 4) {
        text = text.replace(key, "•••");
    }
    if text.chars().count() > 300 {
        text = format!("{}…", text.chars().take(300).collect::<String>());
    }
    text
}

/// Le message d’erreur d’un service compatible OpenAI (`{"error": {"message": …}}`), nettoyé.
pub(super) fn service_message(body: &str, remote: &RemoteProvider) -> Option<String> {
    let value: Value = serde_json::from_str(body).ok()?;
    let message = value["error"]["message"].as_str().or_else(|| value["error"].as_str()).or_else(|| value["detail"].as_str())?;
    Some(scrub(message, remote)).filter(|message| !message.is_empty())
}

pub(super) fn status_failure(reply: &Reply, remote: &RemoteProvider, what: &str) -> AppError {
    let (host, status) = (remote.host(), &reply.status_text);
    let said = service_message(&String::from_utf8_lossy(&reply.body), remote).map(|message| crate::kernel::i18n::fr(format!(" Le service dit : « {message} »"))).unwrap_or_default();
    AppError::new(match reply.status {
        401 | 403 => format!("{host} refuse l’accès ({status}) : clé API manquante ou refusée. Vérifiez la clé dans Réglages › Modèles.{said}"),
        404 => format!("{host} ne connaît pas {what} (404) : vérifiez l’adresse (avec ou sans /v1) et le nom du modèle « {} ».{said}", remote.model),
        429 => format!("{host} limite les appels (429) : trop de demandes ou quota épuisé. Réessayez plus tard.{said}"),
        300..=399 => format!("{host} redirige {what} ({status}) : indiquez l’adresse finale du service."),
        _ => format!("{host} a répondu {status} pour {what}.{said}"),
    })
}

pub(super) fn send_failure(failure: NetFailure, remote: &RemoteProvider, what: &str) -> AppError {
    let host = remote.host();
    AppError::new(match failure {
        NetFailure::BadKey => "La clé API contient des caractères interdits.".to_string(),
        NetFailure::BadAudio => "Audio mal formé.".to_string(),
        NetFailure::Certificate => crate::ai::model_files::certificate_failure(&host),
        NetFailure::Timeout => format!("{host} ne répond pas pour {what} (délai dépassé)."),
        NetFailure::Cut => format!("{host} a interrompu ou mal formé sa réponse pour {what}."),
        NetFailure::Unreachable => format!("{host} est injoignable. Vérifiez l’adresse du service et la connexion au réseau."),
    })
}

/// Envoie à `path` et rend la réponse d’un succès ; une erreur claire, en français, sinon.
pub(super) async fn send(remote: &RemoteProvider, path: &str, timeout: Duration, body: Body, what: &str) -> AppResult<Reply> {
    let reply = service_http::call(remote.url(path), remote.api_key.as_deref(), timeout, body).await.map_err(|failure| send_failure(failure, remote, what))?;
    if !(200..300).contains(&reply.status) {
        return Err(status_failure(&reply, remote, what));
    }
    Ok(reply)
}

pub(super) async fn send_json(remote: &RemoteProvider, path: &str, timeout: Duration, body: Body, what: &str) -> AppResult<Value> {
    let reply = send(remote, path, timeout, body, what).await?;
    serde_json::from_slice(&reply.body).map_err(|_| AppError::new(format!("{} a répondu pour {what} dans un format inattendu (JSON attendu).", remote.host())))
}

/// Exécute un futur de ce client depuis du code synchrone : un fil bloquant du moteur (`spawn_blocking`), ou un fil
/// à soi sans moteur. Jamais depuis un fil asynchrone.
pub fn block_on<F: std::future::Future>(future: F) -> F::Output {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => handle.block_on(future),
        Err(_) => tokio::runtime::Builder::new_current_thread().enable_all().build().expect("moteur asynchrone").block_on(future),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Appels
// ---------------------------------------------------------------------------------------------------------------

/// Essaie le service et rend un message de réussite. `GET /models` d’abord ; un service qui ne l’a pas (404) est
/// essayé par un petit appel de la capacité.
pub async fn test(remote: &RemoteProvider, capability: Capability) -> AppResult<String> {
    if remote.model.is_empty() {
        return Err(AppError::new("Indiquez le nom du modèle du service."));
    }
    let host = remote.host();
    let listed = send_json(remote, "models", TEST_TIMEOUT, Body::Empty, crate::kernel::i18n::fr("la liste des modèles")).await;
    match listed {
        Ok(value) => {
            let ids: Vec<&str> = value["data"].as_array().into_iter().flatten().filter_map(|model| model["id"].as_str()).collect();
            if ids.is_empty() || ids.contains(&remote.model.as_str()) {
                Ok(crate::kernel::i18n::fr(format!("{host} répond : le modèle « {} » est prêt.", remote.model)))
            } else {
                Err(AppError::new(format!("{host} répond, mais ne propose pas le modèle « {} ». Vérifiez son nom.", remote.model)))
            }
        }
        Err(error) if error.message.contains("(404)") => {
            match capability {
                Capability::Embeddings => embed(remote, &["essai".to_string()]).await.map(|_| ())?,
                Capability::Llm | Capability::Vision | Capability::Ocr | Capability::Decisions => {
                    chat(remote, &[ChatMessage::user("Réponds seulement : ok")], ChatOptions { max_tokens: Some(5), json: false }).await.map(|_| ())?
                }
                Capability::Speech => speak(remote, "Bonjour").await.map(|_| ())?,
                Capability::Transcription | Capability::Diarization => {
                    transcribe(remote, wav_bytes(&vec![0.0; 16_000], 16_000), None).await.map(|_| ())?
                }
            }
            Ok(crate::kernel::i18n::fr(format!("{host} répond : le modèle « {} » a fonctionné.", remote.model)))
        }
        Err(error) => Err(error),
    }
}

/// Vecteurs normalisés de `texts`, dans leur ordre (`POST /embeddings`).
pub async fn embed(remote: &RemoteProvider, texts: &[String]) -> AppResult<Vec<Vec<f32>>> {
    if texts.is_empty() {
        return Ok(Vec::new());
    }
    let body = json!({ "model": remote.model, "input": texts, "encoding_format": "float" });
    let value = send_json(remote, "embeddings", EMBED_TIMEOUT, Body::Json(body), crate::kernel::i18n::fr("les vecteurs")).await?;
    let mut rows: Vec<(usize, Vec<f32>)> = value["data"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(position, item)| {
            let index = item["index"].as_u64().map(|index| index as usize).unwrap_or(position);
            let vector: Vec<f32> = serde_json::from_value(item["embedding"].clone()).ok()?;
            Some((index, vector))
        })
        .collect();
    rows.sort_by_key(|(index, _)| *index);
    if rows.len() != texts.len() {
        return Err(AppError::new(format!("{} a rendu {} vecteurs pour {} textes.", remote.host(), rows.len(), texts.len())));
    }
    Ok(rows.into_iter().map(|(_, vector)| normalized(vector)).collect())
}

pub(super) fn normalized(mut vector: Vec<f32>) -> Vec<f32> {
    let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
    if norm > 0.0 {
        vector.iter_mut().for_each(|value| *value /= norm);
    }
    vector
}

pub(super) fn segments_of(value: &Value) -> Vec<Segment> {
    value["segments"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|segment| Segment {
            start: segment["start"].as_f64().unwrap_or(0.0),
            end: segment["end"].as_f64().unwrap_or(0.0),
            text: segment["text"].as_str().unwrap_or_default().trim().to_string(),
            speaker: match &segment["speaker"] {
                Value::String(name) => Some(name.clone()),
                Value::Number(number) => Some(format!("SPEAKER_{number}")),
                _ => None,
            },
        })
        .collect()
}

pub(super) fn transcript_of(value: &Value) -> Transcript {
    let segments = segments_of(value);
    let text = value["text"].as_str().map(str::to_string).unwrap_or_else(|| {
        segments.iter().map(|segment| segment.text.as_str()).collect::<Vec<_>>().join(" ")
    });
    Transcript { text: text.trim().to_string(), segments }
}

pub(super) fn audio_fields(remote: &RemoteProvider, format: &str, language: Option<&str>) -> Vec<(&'static str, String)> {
    let mut fields = vec![("model", remote.model.clone()), ("response_format", format.to_string())];
    if format == "verbose_json" {
        fields.push(("timestamp_granularities[]", "segment".into()));
    }
    if format == "diarized_json" {
        fields.push(("chunking_strategy", "auto".into()));
    }
    if let Some(language) = language.filter(|language| !language.is_empty()) {
        fields.push(("language", language.to_string()));
    }
    fields
}

/// Texte et passages d’un enregistrement WAV (`POST /audio/transcriptions`, `verbose_json`). Un service qui ne
/// connaît pas `verbose_json` (400) est rappelé en `json` : le texte seul, en un passage.
pub async fn transcribe(remote: &RemoteProvider, wav: Vec<u8>, language: Option<&str>) -> AppResult<Transcript> {
    let what = crate::kernel::i18n::fr("la transcription");
    let first = Body::Audio { wav: wav.clone(), fields: audio_fields(remote, "verbose_json", language) };
    let value = match send_json(remote, "audio/transcriptions", AUDIO_TIMEOUT, first, what).await {
        Ok(value) => value,
        Err(error) if error.message.contains(" 400 ") => {
            let again = Body::Audio { wav, fields: audio_fields(remote, "json", language) };
            send_json(remote, "audio/transcriptions", AUDIO_TIMEOUT, again, what).await?
        }
        Err(error) => return Err(error),
    };
    Ok(transcript_of(&value))
}

/// Qui parle quand : les passages et leur locuteur (`POST /audio/transcriptions`, `diarized_json`). Accepte toute
/// réponse avec `segments[].speaker` : le format d’OpenAI (`gpt-4o-transcribe-diarize`) comme un petit serveur maison
/// (pyannote derrière une route compatible). Un passage sans locuteur est écarté.
pub async fn diarize(remote: &RemoteProvider, wav: Vec<u8>, language: Option<&str>) -> AppResult<Vec<Segment>> {
    let body = Body::Audio { wav, fields: audio_fields(remote, "diarized_json", language) };
    let value = send_json(remote, "audio/transcriptions", AUDIO_TIMEOUT, body, crate::kernel::i18n::fr("la reconnaissance des locuteurs")).await?;
    let segments: Vec<Segment> = segments_of(&value).into_iter().filter(|segment| segment.speaker.is_some()).collect();
    if segments.is_empty() {
        return Err(AppError::new(format!(
            "{} n’a pas rendu de locuteurs : le modèle « {} » ne reconnaît pas qui parle.",
            remote.host(),
            remote.model
        )));
    }
    Ok(segments)
}

/// Fréquence du PCM brut que renvoie l’API d’OpenAI (`response_format: "pcm"`).
pub(super) const PCM_RATE: u32 = 24_000;

/// Prononce `text` (`POST /audio/speech`) et rend l’audio. Demande du PCM brut 24 kHz ; un service qui rend un WAV
/// est lu aussi.
pub async fn speak(remote: &RemoteProvider, text: &str) -> AppResult<Audio> {
    let voice = if remote.voice.is_empty() { "alloy" } else { remote.voice.as_str() };
    let body = json!({ "model": remote.model, "input": text, "voice": voice, "response_format": "pcm" });
    let reply = send(remote, "audio/speech", SPEECH_TIMEOUT, Body::Json(body), crate::kernel::i18n::fr("la voix")).await?;
    let bytes = reply.body;
    let wav = bytes.starts_with(b"RIFF") || reply.content_type.is_some_and(|kind| kind.contains("wav"));
    if wav {
        return parse_wav(&bytes).ok_or_else(|| AppError::new(format!("{} a rendu un WAV illisible (PCM 16 bits attendu).", remote.host())));
    }
    Ok(Audio { sample_rate: PCM_RATE, samples: pcm16(&bytes, 1) })
}

pub(super) fn pcm16(bytes: &[u8], channels: usize) -> Vec<f32> {
    let channels = channels.max(1);
    bytes
        .chunks_exact(2 * channels)
        .map(|frame| frame.as_chunks::<2>().0.iter().map(|pair| f32::from(i16::from_le_bytes(*pair)) / 32_768.0).sum::<f32>() / channels as f32)
        .collect()
}

/// Taux d’échantillonnage qu’un son peut avoir. Hors de là, l’en-tête est faux : rééchantillonner demanderait une
/// mémoire démesurée.
pub(super) const WAV_RATES: std::ops::RangeInclusive<u32> = 8_000..=192_000;

/// Un WAV PCM 16 bits, ramené en mono.
pub(super) fn parse_wav(bytes: &[u8]) -> Option<Audio> {
    if !bytes.starts_with(b"RIFF") || bytes.get(8..12)? != b"WAVE" {
        return None;
    }
    let (mut position, mut format) = (12, None);
    while position + 8 <= bytes.len() {
        let id = &bytes[position..position + 4];
        let size = u32::from_le_bytes(bytes[position + 4..position + 8].try_into().ok()?) as usize;
        let body = position + 8;
        if id == b"fmt " {
            let channels = u16::from_le_bytes(bytes.get(body + 2..body + 4)?.try_into().ok()?) as usize;
            let rate = u32::from_le_bytes(bytes.get(body + 4..body + 8)?.try_into().ok()?);
            let bits = u16::from_le_bytes(bytes.get(body + 14..body + 16)?.try_into().ok()?);
            format = Some((channels, rate, bits));
        } else if id == b"data" {
            let (channels, rate, bits) = format?;
            if bits != 16 || !WAV_RATES.contains(&rate) {
                return None;
            }
            // Un flux en continu annonce parfois une taille de données fausse : on prend ce qui est là.
            let end = body.saturating_add(size).min(bytes.len());
            return Some(Audio { sample_rate: rate, samples: pcm16(&bytes[body..end], channels) });
        }
        position = body + size + (size & 1);
    }
    None
}

impl ChatMessage {
    pub fn system(text: impl Into<String>) -> Self {
        Self { role: "system".into(), parts: vec![Part::Text(text.into())] }
    }

    pub fn user(text: impl Into<String>) -> Self {
        Self { role: "user".into(), parts: vec![Part::Text(text.into())] }
    }

    /// Une question sur une image (PNG, JPEG, WebP…).
    pub fn user_with_image(text: impl Into<String>, mime: impl Into<String>, bytes: Vec<u8>) -> Self {
        Self { role: "user".into(), parts: vec![Part::Text(text.into()), Part::Image { mime: mime.into(), bytes }] }
    }

    fn to_json(&self) -> Value {
        // Un message de texte seul reste une chaîne : certains serveurs n’acceptent pas les listes de parties.
        if let [Part::Text(text)] = self.parts.as_slice() {
            return json!({ "role": self.role, "content": text });
        }
        let parts: Vec<Value> = self
            .parts
            .iter()
            .map(|part| match part {
                Part::Text(text) => json!({ "type": "text", "text": text }),
                Part::Image { mime, bytes } => json!({
                    "type": "image_url",
                    "image_url": { "url": format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)) },
                }),
            })
            .collect();
        json!({ "role": self.role, "content": parts })
    }
}

/// La réponse du modèle (`POST /chat/completions`), en texte.
pub async fn chat(remote: &RemoteProvider, messages: &[ChatMessage], options: ChatOptions) -> AppResult<String> {
    let mut body = json!({
        "model": remote.model,
        "messages": messages.iter().map(ChatMessage::to_json).collect::<Vec<_>>(),
        "temperature": 0,
    });
    if let Some(max) = options.max_tokens {
        body["max_tokens"] = json!(max);
    }
    if options.json {
        body["response_format"] = json!({ "type": "json_object" });
    }
    let value = send_json(remote, "chat/completions", CHAT_TIMEOUT, Body::Json(body), crate::kernel::i18n::fr("la réponse")).await?;
    let content = &value["choices"][0]["message"]["content"];
    match content {
        Value::String(text) => Ok(text.clone()),
        Value::Array(parts) => Ok(parts.iter().filter_map(|part| part["text"].as_str()).collect::<Vec<_>>().join("")),
        _ => Err(AppError::new(format!("{} a répondu sans texte.", remote.host()))),
    }
}
