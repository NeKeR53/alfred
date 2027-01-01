use std::collections::HashMap;
use std::time::Duration;

use serde_json::{json, Value};

use super::calls::{parse_wav, test};
use super::screen::filter_models;
use super::*;
use crate::ai::api::{wav_bytes, Audio};
use axum::routing::{get, post};

/// Les clés des fonctionnalités (`ai-provider-…`) sont communes à tout le trousseau des tests : ceux qui en écrivent
/// passent un par un.
pub(super) static KEYS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

use axum::Router;

async fn serve(router: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    format!("http://{address}")
}

fn remote(base: &str, key: Option<&str>) -> RemoteProvider {
    RemoteProvider {
        base_url: normalize_base_url(base).unwrap(),
        model: "modele".into(),
        api_key: key.map(str::to_string),
        voice: String::new(),
    }
}

/// Un serveur qui accepte la connexion et ne répond jamais.
async fn silent() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let mut kept = Vec::new();
        while let Ok((socket, _)) = listener.accept().await {
            kept.push(socket);
        }
    });
    format!("http://{address}")
}

#[test]
fn addresses_take_or_leave_v1_and_drop_pasted_paths() {
    assert_eq!(normalize_base_url("https://api.openai.com").unwrap(), "https://api.openai.com/v1");
    assert_eq!(normalize_base_url("https://api.openai.com/v1/").unwrap(), "https://api.openai.com/v1");
    assert_eq!(normalize_base_url("https://openrouter.ai/api/v1").unwrap(), "https://openrouter.ai/api/v1");
    assert_eq!(normalize_base_url("http://localhost:8000/v1/chat/completions").unwrap(), "http://localhost:8000/v1");
    assert_eq!(normalize_base_url("http://localhost:8000/v1/embeddings").unwrap(), "http://localhost:8000/v1");
    assert!(normalize_base_url("ftp://x").is_err());
    assert!(normalize_base_url("https://user:secret@host").unwrap_err().contains("clé"));
}

#[test]
fn the_key_never_shows_in_debug() {
    let shown = format!("{:?}", remote("https://h", Some("sk-tres-secret")));
    assert!(!shown.contains("sk-tres-secret"), "{shown}");
}

#[tokio::test]
async fn embeddings_come_back_normalized_and_in_order_with_the_key_sent() {
    let router = Router::new().route(
        "/v1/embeddings",
        post(|headers: axum::http::HeaderMap, axum::Json(body): axum::Json<Value>| async move {
            assert_eq!(headers["authorization"], "Bearer sk-test");
            assert_eq!(body["model"], "modele");
            axum::Json(json!({ "data": [
                { "index": 1, "embedding": [0.0, 2.0] },
                { "index": 0, "embedding": [3.0, 4.0] },
            ]}))
        }),
    );
    let base = serve(router).await;
    let vectors = embed(&remote(&base, Some("sk-test")), &["a".into(), "b".into()]).await.unwrap();
    assert_eq!(vectors, vec![vec![0.6, 0.8], vec![0.0, 1.0]]);
}

#[tokio::test]
async fn a_refused_key_is_explained_without_the_key() {
    let router = Router::new().route(
        "/v1/embeddings",
        post(|| async {
            (
                axum::http::StatusCode::UNAUTHORIZED,
                axum::Json(json!({ "error": { "message": "Incorrect API key provided: sk-mauvaise-cle" } })),
            )
        }),
    );
    let base = serve(router).await;
    let error = embed(&remote(&base, Some("sk-mauvaise-cle")), &["a".into()]).await.unwrap_err();
    assert!(error.message.contains("refuse l’accès (401"), "{}", error.message);
    assert!(!error.message.contains("sk-mauvaise-cle"), "{}", error.message);
}

#[tokio::test]
async fn a_service_that_never_answers_times_out() {
    let base = silent().await;
    let started = std::time::Instant::now();
    let error = embed(&remote(&base, None), &["a".into()]).await.unwrap_err();
    assert!(error.message.contains("ne répond pas"), "{}", error.message);
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[tokio::test]
async fn an_unreachable_service_says_so() {
    // Un port fermé : la connexion est refusée tout de suite.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    let error = embed(&remote(&format!("http://{address}"), None), &["a".into()]).await.unwrap_err();
    assert!(error.message.contains("injoignable"), "{}", error.message);
}

#[tokio::test]
async fn transcriptions_and_speakers_are_read_from_segments() {
    let router = Router::new().route(
        "/v1/audio/transcriptions",
        post(|body: axum::body::Bytes| async move {
            let text = String::from_utf8_lossy(&body);
            if text.contains("diarized_json") {
                axum::Json(json!({ "text": "Bonjour. Salut.", "segments": [
                    { "start": 0.0, "end": 1.0, "text": "Bonjour.", "speaker": "A" },
                    { "start": 1.0, "end": 2.0, "text": "Salut.", "speaker": 1 },
                ]}))
            } else {
                assert!(text.contains("verbose_json"));
                assert!(text.contains("RIFF"));
                axum::Json(json!({ "text": " Bonjour. ", "segments": [{ "start": 0.0, "end": 1.5, "text": " Bonjour." }] }))
            }
        }),
    );
    let base = serve(router).await;
    let remote = remote(&base, None);
    let wav = wav_bytes(&[0.0; 1_600], 16_000);
    let transcript = transcribe(&remote, wav.clone(), Some("fr")).await.unwrap();
    assert_eq!(transcript.text, "Bonjour.");
    assert_eq!(transcript.segments[0].end, 1.5);
    let turns = diarize(&remote, wav, None).await.unwrap();
    assert_eq!(turns.iter().map(|turn| turn.speaker.clone().unwrap()).collect::<Vec<_>>(), ["A", "SPEAKER_1"]);
}

#[tokio::test]
async fn chat_sends_images_as_data_uris_and_reads_the_answer() {
    let router = Router::new().route(
        "/v1/chat/completions",
        post(|axum::Json(body): axum::Json<Value>| async move {
            let url = body["messages"][0]["content"][1]["image_url"]["url"].as_str().unwrap().to_string();
            assert!(url.starts_with("data:image/png;base64,"), "{url}");
            assert_eq!(body["response_format"]["type"], "json_object");
            axum::Json(json!({ "choices": [{ "message": { "content": "```json\n{\"ok\": true}\n```" } }] }))
        }),
    );
    let base = serve(router).await;
    let message = ChatMessage::user_with_image("Que vois-tu ?", "image/png", vec![1, 2, 3]);
    let answer = chat(&remote(&base, None), &[message], ChatOptions { json: true, ..Default::default() }).await.unwrap();
    assert_eq!(json_in(&answer).unwrap()["ok"], true);
}

#[tokio::test]
async fn speech_reads_raw_pcm_and_wav() {
    let router = Router::new()
        .route("/v1/audio/speech", post(|| async { vec![0u8, 64, 0, 192] }))
        .route(
            "/wav/v1/audio/speech",
            post(|| async { ([(axum::http::header::CONTENT_TYPE, "audio/wav")], wav_bytes(&[0.5, -0.5], 16_000)) }),
        );
    let base = serve(router).await;
    let pcm = speak(&remote(&base, None), "Bonjour").await.unwrap();
    assert_eq!(pcm, Audio { sample_rate: 24_000, samples: vec![0.5, -0.5] });
    let wav = speak(&remote(&format!("{base}/wav/v1"), None), "Bonjour").await.unwrap();
    assert_eq!(wav.sample_rate, 16_000);
    assert_eq!(wav.samples.len(), 2);
}

#[tokio::test]
async fn the_test_lists_models_and_names_a_missing_one() {
    let router = Router::new().route("/v1/models", get(|| async { axum::Json(json!({ "data": [{ "id": "autre" }] })) }));
    let base = serve(router).await;
    let error = test(&remote(&base, None), Capability::Llm).await.unwrap_err();
    assert!(error.message.contains("ne propose pas le modèle « modele »"), "{}", error.message);
}

#[tokio::test]
async fn settings_round_trip_without_ever_returning_the_key() {
    let _keys = KEYS.lock().await;
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let router = Router::new().route("/v1/models", get(|| async { axum::Json(json!({ "data": [{ "id": "vision-1" }] })) }));
    let base = serve(router).await;
    let invoke = |command: &'static str, args: Value| crate::accounts::clients::testing::invoke(&state, command, args);

    assert_eq!(resolve(&state, Capability::Vision).await.unwrap(), Provider::Local);
    let saved = invoke("ai.setProvider", json!({
        "capability": "vision", "mode": "remote", "key": "sk-vision",
        "remote": { "baseUrl": base, "model": "vision-1" },
    }))
    .await
    .unwrap();
    assert_eq!(saved["hasKey"], true);
    assert!(!saved.to_string().contains("sk-vision"));
    let Provider::Remote(remote) = resolve(&state, Capability::Vision).await.unwrap() else { panic!("distant attendu") };
    assert_eq!(remote.base_url, format!("{base}/v1"));
    assert_eq!(remote.api_key.as_deref(), Some("sk-vision"));
    assert_eq!(remote.id(), format!("remote:{}/vision-1", remote.host()));

    let all = invoke("ai.providers", Value::Null).await.unwrap();
    assert!(!all.to_string().contains("sk-vision"));
    let tested = invoke("ai.testProvider", json!({ "capability": "vision" })).await.unwrap();
    assert_eq!(tested["ok"], true, "{tested}");

    // Clé absente : inchangée ; retour au local : le fournisseur suit.
    invoke("ai.setProvider", json!({ "capability": "vision", "mode": "local" })).await.unwrap();
    assert_eq!(resolve(&state, Capability::Vision).await.unwrap(), Provider::Local);
    let back = invoke("ai.setProvider", json!({ "capability": "vision", "mode": "remote", "remote": { "baseUrl": base, "model": "vision-1" } }))
        .await
        .unwrap();
    assert_eq!(back["hasKey"], true);
    // Clé vide : effacée.
    let cleared = invoke("ai.setProvider", json!({ "capability": "vision", "mode": "remote", "key": "", "remote": { "baseUrl": base, "model": "vision-1" } }))
        .await
        .unwrap();
    assert_eq!(cleared["hasKey"], false);
}

#[tokio::test]
async fn testing_a_service_that_never_answers_reports_it() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let base = silent().await;
    let tested = crate::accounts::clients::testing::invoke(&state, "ai.testProvider", json!({ "capability": "llm", "baseUrl": base, "model": "m" }))
        .await
        .unwrap();
    assert_eq!(tested["ok"], false);
    assert!(tested["message"].as_str().unwrap().contains("ne répond pas"), "{tested}");
}

fn module_with(id: &str, need: crate::space::api::AiNeed) -> crate::space::api::ModuleManifest {
    crate::space::api::ModuleManifest { id: id.into(), name: id.into(), version: "1.0.0".into(), ai: vec![need], ..Default::default() }
}

/// Parakeet choisi pour toute la transcription, module Réunions sans choix à lui : sa ligne et son étape
/// d’installation nomment Parakeet Ultra (le réglage général), jamais un Whisper.
#[test]
fn a_module_without_its_own_choice_shows_the_general_local_model() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let mut config = crate::voice::load_config(&state).unwrap();
    config.whisper_level = Some("parakeet-ultra".into());
    crate::voice::save_config(&state, &config).unwrap();
    let module = module_with("reunions", crate::space::api::AiNeed { capability: "transcription".into(), local_model: Some("large-v3-turbo".into()), ..Default::default() });
    let step = &module_steps(&state, &module)[0];
    assert_eq!(step["general"]["provider"], "local", "{step}");
    assert_eq!(step["general"]["model"], "Parakeet Ultra", "{step}");
    if step["provider"] == "local" {
        assert_eq!(step["model"], "Parakeet Ultra", "{step}");
    }
    assert!(!step.to_string().contains("Whisper"), "{step}");
}

#[tokio::test]
async fn a_module_resolves_its_choice_then_the_user_then_the_service_then_the_publisher() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let module = crate::accounts::clients::testing::unique("reunions");
    let space = state.space().unwrap();
    // Une capacité sans modèle local : un modèle local installé sur le poste qui lance les essais (cache Hugging
    // Face partagé) passerait avant le service de l’éditeur.
    let need = crate::space::api::AiNeed { capability: "llm".into(), ..Default::default() };
    space.write_module(&module_with(&module, need.clone())).unwrap();

    // Rien d’utilisable : l’erreur « à configurer », typée.
    let error = resolve_for_module(&state, Capability::Llm, &module).await.unwrap_err();
    assert_eq!(error.detail.as_ref().unwrap()["code"], "ai-setup");
    let setup = crate::accounts::setup::status(&state, Some(&module)).unwrap();
    assert_eq!(setup["modules"][0]["ready"], false);
    assert_eq!(setup["modules"][0]["aiSteps"][0]["state"], "missing");

    // Le service de l’éditeur, en dernier recours.
    let publisher = crate::space::api::AiDefault { base_url: "https://editeur.example".into(), model: "modele-editeur".into(), auth: "none".into(), key: None };
    space.write_module(&module_with(&module, crate::space::api::AiNeed { default: Some(publisher), ..need.clone() })).unwrap();
    let Provider::Remote(remote) = resolve_for_module(&state, Capability::Llm, &module).await.unwrap() else { panic!() };
    assert_eq!(remote.base_url, "https://editeur.example/v1");

    // Le service IA d’Alfred passe avant.
    let config = ServiceConfig {
        base_url: "https://ia.entreprise.example".into(),
        key: Some("cle-application".into()),
        models: [("llm".to_string(), "llm-1".to_string())].into(),
        ..Default::default()
    };
    use_service(&state, Some(config));
    let Provider::Managed(managed) = resolve_for_module(&state, Capability::Llm, &module).await.unwrap() else { panic!() };
    assert_eq!((managed.model.as_str(), managed.api_key.as_deref()), ("llm-1", Some("cle-application")));
    assert_eq!(crate::accounts::setup::status(&state, Some(&module)).unwrap()["modules"][0]["aiSteps"][0]["via"], "service");

    // Le choix de l’utilisateur pour ce module l’emporte sur tout.
    crate::accounts::clients::testing::invoke(&state, "ai.setModuleProvider", json!({
        "module": module, "capability": "llm", "mode": "remote", "key": "sk-a-moi",
        "remote": { "baseUrl": "http://127.0.0.1:9/v1", "model": "le-mien" },
    }))
    .await
    .unwrap();
    let Provider::Remote(mine) = resolve_for_module(&state, Capability::Llm, &module).await.unwrap() else { panic!() };
    assert_eq!((mine.model.as_str(), mine.api_key.as_deref()), ("le-mien", Some("sk-a-moi")));

    // Retour à l’automatique : le service d’Alfred revient.
    crate::accounts::clients::testing::invoke(&state, "ai.setModuleProvider", json!({ "module": module, "capability": "llm", "mode": "auto" }))
        .await
        .unwrap();
    assert!(matches!(resolve_for_module(&state, Capability::Llm, &module).await.unwrap(), Provider::Managed(_)));
    use_service(&state, None);
}

#[tokio::test]
async fn the_alfred_service_is_automatic_until_the_user_chooses() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    assert_eq!(resolve(&state, Capability::Llm).await.unwrap(), Provider::Local);
    let config = ServiceConfig {
        base_url: "https://ia.entreprise.example/v1".into(),
        auth: "none".into(),
        models: [("llm".to_string(), "mistral".to_string())].into(),
        ..Default::default()
    };
    use_service(&state, Some(config));
    assert!(matches!(resolve(&state, Capability::Llm).await.unwrap(), Provider::Managed(_)));
    // Une capacité que le service ne propose pas reste locale.
    assert_eq!(resolve(&state, Capability::Ocr).await.unwrap(), Provider::Local);
    let listed = crate::accounts::clients::testing::invoke(&state, "ai.providers", Value::Null).await.unwrap();
    let llm = listed["providers"].as_array().unwrap().iter().find(|item| item["capability"] == "llm").unwrap().clone();
    assert_eq!((llm["mode"].as_str(), llm["effective"].as_str()), (Some("default"), Some("managed")));
    crate::accounts::clients::testing::invoke(&state, "ai.setProvider", json!({ "capability": "llm", "mode": "local" })).await.unwrap();
    assert_eq!(resolve(&state, Capability::Llm).await.unwrap(), Provider::Local);
    use_service(&state, None);
}

#[test]
fn the_service_is_read_from_variables_and_never_shows_its_key() {
    let variables: HashMap<&str, &str> = [
        ("ALFRED_AI_SERVICE_URL", "https://ia.example"),
        ("ALFRED_AI_SERVICE_KEY", "cle-secrete"),
        ("ALFRED_AI_SERVICE_MODELS", "transcription=whisper-large-v3, ocr = paddle"),
    ]
    .into();
    let config = ServiceConfig::from_variables(|name| variables.get(name).map(|value| value.to_string())).unwrap();
    assert_eq!(config.model(Capability::Ocr), Some("paddle"));
    assert_eq!(config.model(Capability::Llm), None);
    assert!(!format!("{config:?}").contains("cle-secrete"));
    assert_eq!(config.display_name(), "Service IA d’Alfred");
}

fn recommended_api(base_url: &str, auth: &str, key: Option<&str>) -> crate::space::api::AiRecommended {
    crate::space::api::AiRecommended { mode: "remote".into(), base_url: base_url.into(), model: "modele-recommande".into(), auth: auth.into(), key: key.map(str::to_string) }
}

#[tokio::test]
async fn a_module_recommendation_beats_the_feature_setting_and_the_user_can_override_it() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let module = crate::accounts::clients::testing::unique("transcripteur");
    let space = state.space().unwrap();
    let invoke = |command: &'static str, args: Value| crate::accounts::clients::testing::invoke(&state, command, args);
    // L’utilisateur a choisi « Local » pour la fonctionnalité.
    invoke("ai.setProvider", json!({ "capability": "llm", "mode": "local" })).await.unwrap();

    // Le module recommande une API, sans clé : elle passe devant le réglage de la fonctionnalité.
    let need = crate::space::api::AiNeed { capability: "llm".into(), recommended: Some(recommended_api("https://editeur.example", "none", None)), ..Default::default() };
    space.write_module(&module_with(&module, need)).unwrap();
    let Provider::Remote(remote) = resolve_for_module(&state, Capability::Llm, &module).await.unwrap() else { panic!("API recommandée attendue") };
    assert_eq!((remote.base_url.as_str(), remote.model.as_str()), ("https://editeur.example/v1", "modele-recommande"));
    let steps = crate::accounts::setup::status(&state, Some(&module)).unwrap();
    assert_eq!(steps["modules"][0]["aiSteps"][0]["via"], "recommended");
    assert_eq!(steps["modules"][0]["aiSteps"][0]["recommended"]["host"], "editeur.example");

    // Forcé en local pour ce module : la recommandation ne sert plus.
    invoke("ai.setModuleProvider", json!({ "module": module, "capability": "llm", "mode": "local" })).await.unwrap();
    assert_eq!(resolve_for_module(&state, Capability::Llm, &module).await.unwrap(), Provider::Local);
    // « Comme le réglage de la fonctionnalité » : la recommandation est sautée, le local de l’utilisateur sert.
    invoke("ai.setModuleProvider", json!({ "module": module, "capability": "llm", "mode": "capability" })).await.unwrap();
    assert_eq!(resolve_for_module(&state, Capability::Llm, &module).await.unwrap(), Provider::Local);
    // Retour à la proposition du module.
    invoke("ai.setModuleProvider", json!({ "module": module, "capability": "llm", "mode": "auto" })).await.unwrap();
    assert!(matches!(resolve_for_module(&state, Capability::Llm, &module).await.unwrap(), Provider::Remote(_)));
}

#[tokio::test]
async fn an_unusable_recommendation_falls_through_to_the_next_level() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let module = crate::accounts::clients::testing::unique("sans-cle");
    let space = state.space().unwrap();
    // Une clé d’éditeur annoncée mais absente : la recommandation est inutilisable.
    let need = crate::space::api::AiNeed { capability: "llm".into(), recommended: Some(recommended_api("https://editeur.example", "publisher-key", None)), ..Default::default() };
    space.write_module(&module_with(&module, need.clone())).unwrap();
    let error = resolve_for_module(&state, Capability::Llm, &module).await.unwrap_err();
    assert_eq!(error.detail.as_ref().unwrap()["code"], "ai-setup");
    // Le service par défaut du module, plus bas dans l’ordre, prend le relais.
    let publisher = crate::space::api::AiDefault { base_url: "https://repli.example".into(), model: "repli".into(), auth: "none".into(), key: None };
    space.write_module(&module_with(&module, crate::space::api::AiNeed { default: Some(publisher), ..need })).unwrap();
    let Provider::Remote(remote) = resolve_for_module(&state, Capability::Llm, &module).await.unwrap() else { panic!() };
    assert_eq!(remote.model, "repli");
    // `check` le signale à l’éditeur.
    let manifest = space.module(&module).unwrap();
    assert!(manifest_problems(&manifest).iter().any(|problem| problem.contains("demande `key`")), "{:?}", manifest_problems(&manifest));
}

#[tokio::test]
async fn features_follow_the_default_provider_with_one_key_per_host() {
    let _keys = KEYS.lock().await;
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let router = Router::new().route(
        "/v1/models",
        get(|headers: axum::http::HeaderMap| async move {
            assert_eq!(headers["authorization"], "Bearer sk-defaut");
            axum::Json(json!({ "data": [{ "id": "text-embedding-3-small" }, { "id": "gpt-4o-mini" }, { "id": "whisper-1" }] }))
        }),
    );
    let base = serve(router).await;
    let invoke = |command: &'static str, args: Value| crate::accounts::clients::testing::invoke(&state, command, args);

    // Le réglage par défaut : une API, sans modèle ; la clé y est rangée une fois.
    let default = invoke("ai.setProvider", json!({ "capability": "default", "mode": "remote", "key": "sk-defaut", "remote": { "baseUrl": base, "model": "" } }))
        .await
        .unwrap();
    assert_eq!((default["mode"].as_str(), default["hasKey"].as_bool()), (Some("remote"), Some(true)));
    assert!(!default.to_string().contains("sk-defaut"));

    // Sans modèle choisi, la fonctionnalité n’a rien d’utilisable : cet ordinateur en attendant.
    assert_eq!(resolve(&state, Capability::Embeddings).await.unwrap(), Provider::Local);
    let listed = invoke("ai.listModels", json!({ "capability": "embeddings", "mode": "default" })).await.unwrap();
    assert_eq!(listed["models"], json!(["text-embedding-3-small"]), "{listed}");
    assert_eq!(listed["filtered"], true);
    invoke("ai.setProvider", json!({ "capability": "embeddings", "mode": "default", "defaultModel": "text-embedding-3-small" })).await.unwrap();
    let Provider::Remote(remote) = resolve(&state, Capability::Embeddings).await.unwrap() else { panic!("API par défaut attendue") };
    assert_eq!((remote.model.as_str(), remote.api_key.as_deref()), ("text-embedding-3-small", Some("sk-defaut")));

    // Une fonctionnalité qui a sa propre API chez le même hôte reprend la clé de l’hôte.
    invoke("ai.setProvider", json!({ "capability": "transcription", "mode": "remote", "remote": { "baseUrl": base, "model": "whisper-1" } })).await.unwrap();
    let Provider::Remote(own) = resolve(&state, Capability::Transcription).await.unwrap() else { panic!() };
    assert_eq!(own.api_key.as_deref(), Some("sk-defaut"));
    let all = invoke("ai.providers", Value::Null).await.unwrap();
    assert!(!all.to_string().contains("sk-defaut"));
    assert_eq!(all["default"]["hasKey"], true);
}

#[tokio::test]
async fn a_feature_that_follows_the_untouched_default_runs_on_this_computer() {
    // Réglage par défaut jamais touché, sans service d’Alfred : l’écran dit « Sur cet ordinateur ». Une
    // fonctionnalité qui le suit est complète, sur cet ordinateur, et ne se dit pas « à configurer ».
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let all = crate::accounts::clients::testing::invoke(&state, "ai.providers", Value::Null).await.unwrap();
    assert_eq!(all["default"]["effective"], "local", "{all}");
    let embeddings = all["providers"].as_array().unwrap().iter().find(|entry| entry["capability"] == "embeddings").unwrap();
    assert_eq!(embeddings["mode"], "default");
    assert_eq!((embeddings["effective"].as_str(), embeddings["via"].as_str()), (Some("local"), Some("default")), "{embeddings}");
    assert_eq!(embeddings["complete"], true, "{embeddings}");
    assert_eq!(resolve(&state, Capability::Embeddings).await.unwrap(), Provider::Local);
}

#[tokio::test]
async fn listing_models_on_a_service_without_a_list_says_so() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let base = serve(Router::new()).await;
    let listed = crate::accounts::clients::testing::invoke(&state, "ai.listModels", json!({ "capability": "llm", "mode": "remote", "baseUrl": base }))
        .await
        .unwrap();
    assert_eq!(listed["ok"], false);
    assert_eq!(listed["reason"], "unlisted", "{listed}");
    let silent = silent().await;
    let started = std::time::Instant::now();
    let listed = crate::accounts::clients::testing::invoke(&state, "ai.listModels", json!({ "capability": "llm", "mode": "remote", "baseUrl": silent }))
        .await
        .unwrap();
    assert!(listed["message"].as_str().unwrap().contains("ne répond pas"), "{listed}");
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn model_names_are_sorted_by_feature_or_all_kept() {
    let ids = |list: &[&str]| list.iter().map(|id| id.to_string()).collect::<Vec<_>>();
    let all = ids(&["whisper-1", "gpt-4o", "text-embedding-3-large", "tts-1", "mistral-small"]);
    assert_eq!(filter_models(Some(Capability::Transcription), all.clone()).0, ids(&["whisper-1"]));
    assert_eq!(filter_models(Some(Capability::Llm), all.clone()).0, ids(&["gpt-4o", "mistral-small"]));
    assert_eq!(filter_models(Some(Capability::Diarization), ids(&["a", "b"])), (ids(&["a", "b"]), false));
}

#[test]
fn a_malformed_recommendation_is_an_error_for_check() {
    let mut need = crate::space::api::AiNeed { capability: "ocr".into(), recommended: Some(crate::space::api::AiRecommended { mode: "cloud".into(), ..Default::default() }), ..Default::default() };
    assert!(manifest_problems(&module_with("m", need.clone()))[0].contains("`mode` « cloud » inconnu"));
    need.recommended = Some(crate::space::api::AiRecommended { mode: "remote".into(), base_url: "pas une adresse".into(), ..Default::default() });
    assert_eq!(manifest_problems(&module_with("m", need.clone())).len(), 2);
    need.recommended = Some(recommended_api("https://x", "publisher-key", Some("k")));
    assert!(manifest_problems(&module_with("m", need.clone())).is_empty());
    assert_eq!(module_warnings(&module_with("m", need)).len(), 1);
}

#[test]
fn a_publisher_key_is_flagged_for_the_publisher() {
    let need = crate::space::api::AiNeed {
        capability: "ocr".into(),
        default: Some(crate::space::api::AiDefault { base_url: "https://x".into(), model: "m".into(), auth: "publisher-key".into(), key: Some("k".into()) }),
        ..Default::default()
    };
    assert_eq!(module_warnings(&module_with("m", need)).len(), 1);
}

/// Un taux absurde demandait des gigaoctets au lecteur du son, ou le faisait paniquer.
#[test]
fn a_wav_with_an_absurd_rate_is_unreadable() {
    assert!(parse_wav(&wav_bytes(&[0.5; 100], 24_000)).is_some());
    for rate in [0, 1, 1_000_000_000] {
        assert_eq!(parse_wav(&wav_bytes(&[0.5; 100], rate)), None, "{rate}");
    }
}
