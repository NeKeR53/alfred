use super::engine::load_installed;
use super::laya::Laya;
use super::questions::{Kind, Question, Request};
use super::*;
use crate::ai::model_files::Installed;
use super::answers::{round4, Answer};
use super::laya::clamp_temperature;
use super::questions::{parse_questions, python_json};

#[tokio::test(flavor = "multi_thread")]
async fn a_service_decides_with_the_same_answer_shape() {
    use axum::routing::post;
    let router = axum::Router::new().route(
        "/v1/chat/completions",
        post(|| async {
            axum::Json(json!({ "choices": [{ "message": { "content": "{\"answers\": {\"decision\": [0.2, 0.8]}}" } }] }))
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let remote = crate::ai::ai_providers::RemoteProvider {
        base_url: format!("http://{address}/v1"),
        model: "m".into(),
        api_key: None,
        voice: String::new(),
    };
    let request = parse_request(&json!({ "text": "Bonjour", "type": "yesno", "question": "Salutation ?" })).unwrap();
    let answer = tokio::task::spawn_blocking(move || decide_with_service(&remote, &request)).await.unwrap().unwrap();
    assert_eq!(answer["answer"], true);
    assert_eq!(answer["probability"], 0.8);
    assert_eq!(answer["truncated"], false);
}

#[test]
fn python_json_matches_json_dumps() {
    let value = json!({ "corps": "Été \"chaud\"\n", "n": [1, 2.5, true, null], "objet": {} });
    assert_eq!(python_json(&value), r#"{"corps": "Été \"chaud\"\n", "n": [1, 2.5, true, null], "objet": {}}"#);
}

#[test]
fn questions_render_like_the_package() {
    let choice = Question::parse("q", &json!({ "question": "Qui ?", "choices": [["a", "premier"], "b", { "label": "c", "description": "" }] })).unwrap();
    assert_eq!(choice.options, ["a: premier", "b", "c"]);
    assert_eq!(choice.labels, ["a", "b", "c"]);
    let score = Question::parse("q", &json!({ "type": "score", "question": "Combien ?", "choices": ["peu", { "x": 1 }] })).unwrap();
    assert_eq!(score.options, ["level 0: peu", "level 1: {\"x\": 1}"]);
    let yesno = Question::parse("q", &json!({ "type": "yesno", "question": "Vrai ?", "choices": { "yes": "oui" } })).unwrap();
    assert_eq!(yesno.options, ["false: no, the statement does not hold", "true: oui"]);
    assert!(Question::parse("q", &json!({ "question": "Qui ?", "choices": ["a", "a"] })).is_err());
    assert!(Question::parse("q", &json!({ "type": "choice", "question": "Qui ?" })).is_err());
    assert!(Question::parse("q", &json!({ "question": "Qui ?", "choices": [] })).is_err());
    assert!(Question::parse("q", &json!({ "question": "Qui ?", "choices": {} })).is_err());
    assert!(Question::parse("q", &json!({ "type": "autre", "question": "Qui ?", "choices": ["a"] })).is_err());
}

#[test]
fn requests_take_a_single_question_a_list_or_a_preset() {
    let single = parse_request(&json!({ "text": "Bonjour", "question": "Quoi ?", "choices": ["a", "b"] })).unwrap();
    assert!(single.single);
    assert_eq!(single.questions.len(), 1);
    let preset = parse_request(&json!({ "text": "Bonjour", "preset": "email" })).unwrap();
    assert_eq!(preset.state, json!({ "body": "Bonjour" }));
    assert_eq!(preset.questions.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["category", "is_spam", "is_phishing", "urgency", "needs_reply"]);
    assert!(parse_request(&json!({ "text": "Bonjour", "preset": "inconnu" })).is_err());
    assert!(parse_request(&json!({ "text": " ", "question": "Quoi ?", "choices": ["a"] })).is_err());
    let listed = parse_request(&json!({ "text": "x", "questions": [["b", { "question": "?", "choices": ["1"] }], ["a", { "type": "yesno", "question": "?" }]] })).unwrap();
    assert_eq!(listed.questions.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["b", "a"]);
}

#[test]
fn answers_decode_like_the_package() {
    let question = Question::parse("q", &json!({ "question": "?", "choices": ["a", "b", "c"] })).unwrap();
    let answer = Answer::decode(&question, &[2.0, 0.0, 0.0], 1.0, false);
    let p0 = 2f64.exp() / (2f64.exp() + 2.0);
    assert!((answer.confidence - p0).abs() < 1e-9);
    let value = answer.to_json();
    assert_eq!(value["choice"], "a");
    assert_eq!(value["confidence"], json!(round4(p0)));
    let yesno = Question::parse("q", &json!({ "type": "yesno", "question": "?" })).unwrap();
    let value = Answer::decode(&yesno, &[0.0, 1.0], 1.0, false).to_json();
    assert_eq!(value["answer"], true);
    assert_eq!(clamp_temperature(0.1), 0.5);
}

#[test]
fn without_the_model_a_decision_points_to_the_settings() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(&dir.path().join("data")).unwrap();
    assert_eq!(model_status(&state)["status"], "missing");
    let error = model(&state).err().unwrap();
    assert!(error.message.contains("Réglages › Modèles"), "{}", error.message);
}

#[test]
fn a_model_in_a_format_alfred_does_not_know_says_so() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("encoder")).unwrap();
    std::fs::create_dir_all(dir.path().join("tokenizer")).unwrap();
    // Une révision plus récente dont la configuration a changé de forme.
    std::fs::write(dir.path().join("encoder/config.json"), r#"{"architecture": "autre"}"#).unwrap();
    for file in ["rl_agent_config.json", "tokenizer/tokenizer.json", "model.safetensors"] {
        std::fs::write(dir.path().join(file), "{}").unwrap();
    }
    let installed = Installed { dir: dir.path().to_path_buf(), revision: "2fa0c067f72703cb90024d119bc7eff361b03d84".into() };
    let Err(error) = load_installed(&installed, true) else { panic!("chargé") };
    assert!(error.message.starts_with("Modèle de décision : la version 2fa0c06 du modèle convaiinnovations/laya-multilingual n’est pas prise en charge par cette version d’Alfred ("), "{}", error.message);
    assert!(error.message.ends_with("Une mise à jour d’Alfred est nécessaire."), "{}", error.message);
    assert!(!error.message.contains("Modèle de décision : la version 2fa0c06 du modèle convaiinnovations/laya-multilingual n’est pas prise en charge par cette version d’Alfred (Modèle"));
}

#[test]
fn a_module_that_asks_for_decisions_is_recognized_by_its_code() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("pages")).unwrap();
    std::fs::create_dir_all(dir.path().join("node_modules/x")).unwrap();
    std::fs::write(dir.path().join("pages/liste.tsx"), "export default function Page() { return null; }").unwrap();
    std::fs::write(dir.path().join("node_modules/x/index.js"), "ai.decide()").unwrap();
    assert!(!uses_decisions(dir.path()));
    std::fs::write(dir.path().join("pages/tri.tsx"), "const tri = await ai.decide({ text, preset: \"email\" });").unwrap();
    assert!(uses_decisions(dir.path()));
}

/// Le vrai modèle, s’il est déjà téléchargé dans `ALFRED_LAYA_DIR` : mêmes décisions que le paquet Python `laya`
/// 0.4.35 sur les cas de `decisions_golden.json` (même choix, probabilités et confiances à 0,01 près).
#[test]
#[ignore]
fn the_local_model_decides_like_the_python_package() {
    let Ok(dir) = std::env::var("ALFRED_LAYA_DIR") else { return };
    // La carte graphique s’il y en a une, puis le processeur.
    let cpu_only: &[bool] = if crate::ai::adapters::laya_candle::has_gpu() { &[false, true] } else { &[true] };
    for &cpu_only in cpu_only {
        eprintln!("— candle{}", if cpu_only { " processeur" } else { " carte graphique" });
        decides_like_the_python_package_on(|| Laya::load(Path::new(&dir), cpu_only));
    }
    #[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
    for cpu_only in [false, true] {
        eprintln!("— ggml {}", if cpu_only { "processeur" } else { "carte graphique" });
        decides_like_the_python_package_on(|| Laya::load_ggml(Path::new(&dir), cpu_only));
    }
}

fn decides_like_the_python_package_on(load: impl FnOnce() -> AppResult<Laya>) {
    let started = std::time::Instant::now();
    let model = load().unwrap();
    eprintln!("chargement : {:?} ({})", started.elapsed(), model.network.device());
    let single = parse_request(&json!({
        "text": "Bonjour, pouvez-vous m’envoyer la facture de mars avant vendredi ? Merci, Claire",
        "question": "De quoi parle ce message ?",
        "choices": ["facture", "rendez-vous", "réclamation", "autre"],
    }))
    .unwrap();
    for round in 1..=3 {
        let started = std::time::Instant::now();
        model.decide(&single).unwrap();
        eprintln!("décision simple n° {round} : {:?}", started.elapsed());
    }
    let cases: Vec<Value> = serde_json::from_str(include_str!("../decisions_golden.json")).unwrap();
    let mut worst = 0f64;
    for case in &cases {
        let name = case["name"].as_str().unwrap();
        let request = Request { state: case["state"].clone(), questions: parse_questions(&case["questions"]).unwrap(), single: false };
        let started = std::time::Instant::now();
        let answers = model.decide(&request).unwrap();
        eprintln!("{name} : {:?}", started.elapsed());
        for (id, answer) in &answers {
            let expected = &case["answers"][id];
            let mut check = |what: &str, got: f64, want: &Value| {
                let want = want.as_f64().unwrap_or_else(|| panic!("{name}/{id} : {what} absent"));
                worst = worst.max((got - want).abs());
                assert!((got - want).abs() <= 0.01, "{name}/{id} : {what} = {got}, le paquet donne {want}");
            };
            check("answer_confidence", answer.confidence, &expected["answer_confidence"]);
            check("confidence", if answer.kind == Kind::YesNo { answer.confidence } else { answer.concentration }, &expected["confidence"]);
            match answer.kind {
                Kind::Choice => {
                    assert_eq!(answer.labels[answer.best()], expected["choice"].as_str().unwrap(), "{name}/{id}");
                    for (label, p) in answer.labels.iter().zip(&answer.probabilities) {
                        check(label, *p, &expected["probabilities"][label]);
                    }
                }
                Kind::Score => {
                    check("score", answer.expected_level(), &expected["score"]);
                    for (index, p) in answer.probabilities.iter().enumerate() {
                        check("probabilité", *p, &expected["probabilities"][index.to_string()]);
                    }
                }
                Kind::YesNo => check("noul", answer.probabilities[1], &expected["noul"]),
            }
        }
    }
    eprintln!("plus grand écart avec le paquet Python : {worst}");
}
