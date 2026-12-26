//! L’aiguilleur de la pastille de bout en bout, avec un faux modèle et une fausse coquille : la demande part chez
//! Alfred ou droit chez l’agent, le choix d’Alfred devient un exemple, les corrections comptent, et un modèle qui ne
//! répond jamais ne retient pas la pastille.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::model::{self, Read};
use super::store::Source;
use super::vega::{EngineAnswer, Question};
use super::*;
use crate::clients::testing::test_state;

/// Traits d’une demande : un motif par sujet (mails, agenda, le reste), et un peu de bruit propre au texte. Comme le
/// vrai lecteur, qui lit le sens, une demande générale ou pour plusieurs domaines du jeu de départ d’Alfred est « le
/// reste », même si elle nomme des rendez-vous. Une question sur un agent aussi, et une suite a son propre motif.
fn features(text: &str) -> Vec<f32> {
    let lower = text.to_lowercase();
    let about = ["à quoi sert", "explique-moi comment marche", "change la mission"].iter().any(|start| lower.starts_with(start))
        || lower.ends_with("tu me conseilles ?")
        || (lower.starts_with("fais le point sur") && lower.contains(" et sur "));
    let topic = if depart::FOLLOW_EXAMPLES.contains(&text) || lower.starts_with("et ") {
        3
    } else if about || depart::ALFRED_EXAMPLES.contains(&text) {
        2
    } else if lower.contains("mail") {
        0
    } else if lower.contains("agenda") || lower.contains("réunion") || lower.contains("rendez-vous") {
        1
    } else {
        2
    };
    let mut seed = text.bytes().fold(1469598103934665603u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(1099511628211));
    (0..6144)
        .map(|index| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let noise = ((seed >> 33) as f32 / (1u64 << 31) as f32 - 0.5) * 0.2;
            // Le sens occupe une bonne part des traits, comme chez le vrai lecteur : sinon la tête, qui ramène chaque
            // trait à la même échelle, ne verrait presque que du bruit.
            let signal = if index / 512 == topic { 1.0 } else { 0.0 };
            signal + noise
        })
        .collect()
}

fn fake_read(text: &str, question: &Question) -> Read {
    let n = question.labels.len();
    Read {
        features: features(text),
        engine: EngineAnswer { probs: vec![1.0 / n as f64; n], confidence: 1.0 / n as f64, set: None, abstain: true, unbound: false, steps: 12, energy: 0.0 },
        tokens: 10,
        ms: 1,
    }
}

fn agents_only() -> (Arc<AppState>, tempfile::TempDir) {
    let (state, dir) = test_state();
    for (id, name, mission) in [("mails", "Mails", "Lit, trie et rédige mes mails."), ("agenda", "Agenda", "Tient mon agenda et mes rendez-vous.")] {
        crate::agent_roster::save_by_user(&state, &json!({ "id": id, "name": name, "mission": mission, "instructions": mission, "skills": [] })).unwrap();
    }
    (state, dir)
}

fn with_agents() -> (Arc<AppState>, tempfile::TempDir) {
    let (state, dir) = agents_only();
    model::tests::set_fake(&state, Arc::new(|text, question| Ok(fake_read(text, question))));
    (state, dir)
}

/// Exemples variés pour chaque choix, comme Alfred les aurait rangés.
fn teach(state: &AppState) {
    let topics = [
        ("mails", ["Lis mes mails", "Réponds au mail de Paul", "Trie mes mails du jour", "Résume le dernier mail", "Des mails urgents ?", "Archive les mails lus", "Brouillon de mail pour Marc", "Mails non lus ?", "Transfère ce mail à Léa", "Cherche le mail du notaire"]),
        ("agenda", ["Mon agenda demain", "Déplace la réunion de 10 h", "Pose un rendez-vous jeudi", "Quelles réunions cette semaine ?", "Annule le rendez-vous du dentiste", "Mon agenda de lundi", "Réunion avec Paul vendredi", "Libère mon agenda à midi", "Prochain rendez-vous ?", "Ajoute une réunion d’équipe"]),
        ("alfred", ["Quelle heure est-il ?", "Crée un agent pour la compta", "Raconte une blague", "Merci", "Fais le point sur tout", "Qui es-tu ?", "Aide-moi", "Quelle météo demain ?", "Ouvre les réglages", "Bonjour"]),
    ];
    for (label, texts) in topics {
        for text in texts {
            learn(state, pastille::ID, text, label, Source::Alfred).unwrap();
        }
    }
}

/// Répond aux demandes `pill:agent` de la pastille comme la coquille : rend les demandes reçues.
async fn shell(state: &Arc<AppState>, replies: Vec<Value>, before: impl Fn(&Value) + Send + 'static) -> Vec<Value> {
    let mut seen = Vec::new();
    let started = Instant::now();
    while seen.len() < replies.len() && started.elapsed() < Duration::from_secs(10) {
        for request in state.waiting_ui(crate::pill::AGENT_REQUEST) {
            let id = request["requestId"].as_str().unwrap_or_default().to_string();
            if seen.iter().any(|known: &Value| known["requestId"] == json!(id)) {
                continue;
            }
            before(&request);
            let reply = replies[seen.len()].clone();
            seen.push(request);
            state.resolve_ui(&id, Ok(reply)).unwrap();
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    seen
}

fn examples(state: &AppState) -> Vec<store::Example> {
    store::current(&store(state, pastille::ID).unwrap().examples().unwrap())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_pastille_works_when_the_model_never_answers() {
    let (state, _dir) = with_agents();
    model::tests::set_fake(
        &state,
        Arc::new(|text, question| {
            std::thread::sleep(Duration::from_secs(3));
            Ok(fake_read(text, question))
        }),
    );
    let started = Instant::now();
    let generation = 1;
    let said = crate::pill::questions::Said { words: Some("Lis mes mails".into()), mockup: None };
    let send = crate::pill::send(&state, generation, None, "Lis mes mails".into(), None, vec![], said);
    let (_, seen) = tokio::join!(send, shell(&state, vec![json!({ "conversation": "c-alfred", "status": "done", "text": "Voilà tes mails." })], |_| {}));
    assert_eq!(seen.len(), 1, "la demande est partie");
    assert!(started.elapsed() < Duration::from_millis(2500), "la pastille n’a pas attendu le modèle : {:?}", started.elapsed());
    assert_eq!(seen[0]["pastille"], true, "Alfred prend la demande : {}", seen[0]);
    // Alfred n’a confié la demande à personne : elle était pour lui.
    let learned = examples(&state);
    assert_eq!(learned.len(), 1);
    assert_eq!((learned[0].label.as_str(), learned[0].source), ("alfred", Source::Alfred));
}

#[tokio::test(flavor = "multi_thread")]
async fn without_the_model_alfred_takes_the_request_and_the_failure_is_no_choice() {
    let (state, _dir) = agents_only();
    // Aucun faux : le vrai modèle manque dans les tests.
    assert!(pastille::route(&state, "Lis mes mails", None).await.target.is_none());
    let error = crate::blocking::run(|| decide(&state, pastille::ID, "Lis mes mails")).unwrap_err();
    assert!(error.message.contains("pas installé"), "{}", error.message);
    assert!(decide(&state, "messagerie/tri", "x").unwrap_err().message.contains("Aucune décision apprise"));
}

#[tokio::test(flavor = "multi_thread")]
async fn alfreds_choice_becomes_an_example_and_shadow_mode_measures_it() {
    let (state, _dir) = with_agents();
    let decided = decide(&state, pastille::ID, "Lis mes mails").unwrap();
    assert_eq!(decided.route, "review", "sans exemple, rien ne part seul");
    assert!(decided.shadow);
    let said = crate::pill::questions::Said { words: Some("Lis mes mails".into()), mockup: None };
    let send = crate::pill::send(&state, 1, None, "Lis mes mails".into(), None, vec![], said);
    let reply = json!({ "conversation": "c-alfred", "status": "done", "text": "C’est confié à Mails." });
    let inside = state.clone();
    let (_, seen) = tokio::join!(send, shell(&state, vec![reply], move |request| {
        // Pendant son tour, Alfred confie la demande à Mails (`send_to_agent`).
        confides(&inside, request["conversation"].as_str().unwrap(), "mails", None);
    }));
    assert_eq!(seen.len(), 1);
    let learned = examples(&state);
    assert_eq!(learned.last().map(|example| example.label.as_str()), Some("mails"));
    assert!(crate::pill::arrows::of("Lis mes mails").is_empty(), "sans certitude : pas de flèche, même quand Alfred confie");
    let measures = store(&state, pastille::ID).unwrap().measures();
    assert_eq!(measures.compared, 1, "{measures:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn alfreds_choice_against_the_router_corrects_it_without_the_user() {
    let (state, _dir) = with_agents();
    let guessed = decide(&state, pastille::ID, "Lis mes mails").unwrap().choice;
    let other = ["mails", "agenda", "alfred"].into_iter().find(|label| *label != guessed).unwrap();
    learn(&state, pastille::ID, "Lis mes mails", other, Source::Alfred).unwrap();
    let agreed = decide(&state, pastille::ID, "Mon prochain rendez-vous").unwrap().choice;
    learn(&state, pastille::ID, "Mon prochain rendez-vous", &agreed, Source::Alfred).unwrap();
    let learned = examples(&state);
    assert_eq!((learned[0].source, learned[0].weight), (Source::Correction, 3.0), "Alfred contredit l’aiguilleur : il le corrige");
    assert_eq!((learned[1].source, learned[1].weight), (Source::Alfred, 1.0), "Alfred est d’accord : un exemple simple");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sure_route_goes_straight_to_the_agent_and_a_refusal_comes_back_to_alfred() {
    let (state, _dir) = with_agents();
    teach(&state);
    let report = fit(&state, pastille::ID).unwrap();
    assert!(!report.shadow && report.served, "{report:?}");
    let decided = decide(&state, pastille::ID, "Lis les mails de Paul").unwrap();
    assert_eq!((decided.choice.as_str(), decided.route), ("mails", "auto"), "{decided:?}");
    assert_eq!(decide(&state, pastille::ID, "Une blague, vite").unwrap().choice, "alfred");

    // La demande part droit dans le fil de Mails, marquée comme venant de l’utilisateur.
    let said = crate::pill::questions::Said { words: Some("Lis les mails de Paul".into()), mockup: None };
    let send = crate::pill::send(&state, 1, None, "Lis les mails de Paul".into(), None, vec![], said);
    let reply = json!({ "conversation": "c-mails", "status": "done", "text": "Paul t’a écrit deux fois." });
    let (_, seen) = tokio::join!(send, shell(&state, vec![reply], |_| {}));
    assert_eq!(seen[0]["conversation"], "agent:mails", "{}", seen[0]);
    assert_eq!(seen[0]["pastille"], false);
    assert_eq!(seen[0]["said"], "Lis les mails de Paul", "les mots de l’utilisateur partent avec la demande (AP-83)");
    assert!(seen[0]["contexts"].to_string().contains("aiguilleur"));
    assert_eq!(store(&state, pastille::ID).unwrap().measures().routed, 1);
    assert!(crate::pill::arrows::of("Lis les mails de Paul").contains(&Some("mails".into())), "« → Mails »");
    let before = examples(&state).len();
    assert_eq!(before, 30, "une route seule n’apprend rien d’elle-même");

    // Mails dit que ce n’est pas pour lui : Alfred reprend, et son choix compte triple.
    let said = crate::pill::questions::Said { words: Some("Lis les mails du rendez-vous".into()), mockup: None };
    let text = "Lis les mails du rendez-vous";
    assert_eq!(decide(&state, pastille::ID, text).unwrap().choice, "mails");
    let send = crate::pill::send(&state, 1, None, text.into(), None, vec![], said);
    let replies = vec![
        json!({ "conversation": "c-mails", "status": "done", "text": "" }),
        json!({ "conversation": "c-alfred", "status": "done", "text": "C’est confié à Agenda." }),
    ];
    let state_for_shell = state.clone();
    let inside = state.clone();
    let (_, seen) = tokio::join!(send, shell(&state, replies, move |request| {
        if request["conversation"] == "agent:mails" {
            crate::agent_roster::bind(&state_for_shell, "c-mails", "mails").unwrap();
            pastille::reroute(&state_for_shell, "c-mails").unwrap();
        } else {
            confides(&inside, request["conversation"].as_str().unwrap(), "agenda", None);
        }
    }));
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[1]["pastille"], true);
    assert!(seen[1]["contexts"].to_string().contains("n’est pas pour lui"), "{}", seen[1]["contexts"]);
    let learned = examples(&state);
    let last = learned.iter().find(|example| example.text == text).unwrap();
    assert_eq!((last.label.as_str(), last.source), ("agenda", Source::Correction));
    // La flèche suit : « → Mails », plus de flèche pendant qu’Alfred choisit, puis « → Agenda ».
    assert_eq!(crate::pill::arrows::of(text), [Some("mails".into()), None, Some("agenda".into())]);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_recent_request_of_the_user_is_corrected() {
    let (state, _dir) = with_agents();
    teach(&state);
    fit(&state, pastille::ID).unwrap();
    let routed = pastille::route(&state, "Lis les mails de Paul", None).await.target;
    assert_eq!(routed.map(|target| target.id), Some("mails".to_string()));
    let refused = pastille::correct_by_tool(&state, "c-alfred", &json!({ "text": "Un texte jamais dit", "choice": "agenda" })).unwrap_err();
    assert!(refused.message.contains("mots exacts"), "{}", refused.message);
    let refused = pastille::correct_by_tool(&state, "c-alfred", &json!({ "text": "Lis les mails de Paul", "choice": "compta" })).unwrap_err();
    assert!(refused.message.contains("n’est pas un choix"), "{}", refused.message);
    let done = pastille::correct_by_tool(&state, "c-alfred", &json!({ "text": "lis les mails de  Paul", "choice": "Agenda" })).unwrap();
    assert!(done["next"].as_str().unwrap().contains("Agenda"), "{done}");
    let learned = examples(&state);
    let corrected = learned.iter().find(|example| example.text == "Lis les mails de Paul").unwrap();
    assert_eq!((corrected.label.as_str(), corrected.source, corrected.weight), ("agenda", Source::Correction, 3.0));
    assert!(crate::pill::arrows::of("Lis les mails de Paul").contains(&Some("agenda".into())), "la flèche suit la correction");
    // Un agent corrige aussi l’aiguilleur (AP-101).
    crate::agent_roster::bind(&state, "c-agenda", "agenda").unwrap();
    assert!(pastille::correct_by_tool(&state, "c-agenda", &json!({ "text": "Lis les mails de Paul", "choice": "mails" })).is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn changed_choices_relearn_only_this_head_and_keep_the_examples() {
    let (state, _dir) = with_agents();
    teach(&state);
    fit(&state, pastille::ID).unwrap();
    crate::agent_roster::save_by_user(&state, &json!({ "id": "tickets", "name": "Tickets", "mission": "Suit mes tickets Jira.", "instructions": "Jira.", "skills": [] })).unwrap();
    let decided = decide(&state, pastille::ID, "Lis les mails de Paul").unwrap();
    assert_eq!(decided.route, "review", "{decided:?}");
    assert!(decided.reason.contains("choix changés"), "{}", decided.reason);
    let report = fit(&state, pastille::ID).unwrap();
    assert_eq!((report.examples - report.start, report.set_aside), (30, 0));
    // Agenda retiré : ses exemples restent dans le fichier, écartés ; ils reviendraient avec lui.
    crate::agent_roster::remove(&state, "agenda").unwrap();
    let report = fit(&state, pastille::ID).unwrap();
    assert_eq!((report.examples - report.start, report.set_aside), (20, 10), "{report:?}");
    assert!(report.start > depart::ALFRED_EXAMPLES.len(), "les exemples de départ d’Agenda partent avec lui : {report:?}");
    assert_eq!(store(&state, pastille::ID).unwrap().examples().unwrap().len(), 30);
    let listed = list(&state).unwrap();
    assert_eq!(listed["decisions"][0]["id"], "pastille/agent");
    assert_eq!(listed["decisions"][0]["setAside"], 10);
}

#[tokio::test(flavor = "multi_thread")]
async fn start_examples_route_from_the_first_day_and_alfred_writes_better_ones() {
    let (state, _dir) = with_agents();
    let report = fit(&state, pastille::ID).unwrap();
    assert!(!report.shadow && report.served && report.examples == report.start, "{report:?}");
    let decided = decide(&state, pastille::ID, "Lis les mails de Paul").unwrap();
    assert_eq!((decided.choice.as_str(), decided.route), ("mails", "auto"), "{decided:?}");
    assert_eq!(decide(&state, pastille::ID, "Une blague, vite").unwrap().choice, "alfred");
    assert!(examples(&state).is_empty(), "les exemples de départ ne sont jamais rangés avec les vrais");
    assert_eq!(pastille::route(&state, "Lis les mails de Paul", None).await.target, None, "le repli de la fiche ne route jamais seul");

    // Alfred écrit les exemples de Mails d’après sa fiche ; sa consigne de pastille le lui demande.
    let missing = pastille::missing_examples(&state);
    assert_eq!(missing.len(), 2, "{missing:?}");
    let asked = pastille::alfred_context(None, None, &missing).unwrap();
    assert!(asked["text"].as_str().unwrap().contains("alfred agent_examples --agent mails"), "{asked}");
    let written = json!({ "agent": "mails", "examples": ["Lis-moi mes nouveaux mails", "Réponds au mail de Claire", "Trie ma boîte mail", "Des mails de la banque ?", "Supprime les mails publicitaires", "Résume le mail de Paul", "Écris un mail à Léa", "Combien de mails non lus ?"] });
    crate::agent_roster::bind(&state, "c-agenda", "agenda").unwrap();
    let too_few = json!({ "agent": "mails", "examples": ["Lis mes mails"] });
    assert!(crate::agent_tools::run_tool(&state, "c-alfred", "agent_examples", &too_few).await.is_err());
    // Un agent les écrit aussi (AP-101).
    crate::agent_tools::run_tool(&state, "c-agenda", "agent_examples", &written).await.unwrap();
    assert_eq!(pastille::missing_examples(&state).iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["agenda"]);
    let mails: Vec<String> = starts(&state, pastille::ID).unwrap().into_iter().filter(|example| example.label == "mails").map(|example| example.text).collect();
    assert_eq!(mails.len(), 8, "{mails:?}");
    let refit = fit(&state, pastille::ID).unwrap();
    assert_ne!(refit.start_key, report.start_key, "de nouveaux exemples de départ : la tête réapprend");
    assert_eq!(pastille::route(&state, "Lis les mails de Paul", None).await.target.map(|target| target.id), Some("mails".into()), "exemples écrits par Alfred : la demande part seule");
}


/// Un tour de la pastille avec l’aiguilleur sûr de lui : la demande part chez Mails, qui répond.
async fn sent_alone(state: &Arc<AppState>, text: &str) {
    let said = crate::pill::questions::Said { words: Some(text.into()), mockup: None };
    let send = crate::pill::send(state, 1, None, text.into(), None, vec![], said);
    let reply = json!({ "conversation": "c-mails", "status": "done", "text": "Fait." });
    let (_, seen) = tokio::join!(send, shell(state, vec![reply], |_| {}));
    assert_eq!(seen[0]["conversation"], "agent:mails", "{}", seen[0]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_returned_request_counts_as_one_correction() {
    let (state, _dir) = with_agents();
    teach(&state);
    fit(&state, pastille::ID).unwrap();
    let text = "Lis les mails de Zoé";
    let said = crate::pill::questions::Said { words: Some(text.into()), mockup: None };
    let send = crate::pill::send(&state, 1, None, text.into(), None, vec![], said);
    let replies = vec![
        json!({ "conversation": "c-mails", "status": "done", "text": "" }),
        json!({ "conversation": "c-alfred", "status": "done", "text": "C’est confié à Agenda." }),
    ];
    let shell_state = state.clone();
    let inside = state.clone();
    tokio::join!(send, shell(&state, replies, move |request| {
        if request["conversation"] == "agent:mails" {
            crate::agent_roster::bind(&shell_state, "c-mails", "mails").unwrap();
            pastille::reroute(&shell_state, "c-mails").unwrap();
        } else {
            confides(&inside, request["conversation"].as_str().unwrap(), "agenda", None);
        }
    }));
    let measures = store(&state, pastille::ID).unwrap().measures();
    assert_eq!((measures.routed, measures.corrected), (1, 1), "{measures:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_sent_again_by_alfred_is_not_a_route_of_the_router() {
    let (state, _dir) = with_agents();
    teach(&state);
    fit(&state, pastille::ID).unwrap();
    sent_alone(&state, "Lis les mails de Léon").await;
    pastille::correct_by_tool(&state, "c-alfred", &json!({ "text": "Lis les mails de Léon", "choice": "agenda" })).unwrap();
    let seen = shell(&state, vec![json!({ "conversation": "c-agenda", "status": "done", "text": "Fait." })], |_| {}).await;
    assert_eq!(seen[0]["conversation"], "agent:agenda", "la demande repart");
    let measures = store(&state, pastille::ID).unwrap().measures();
    assert_eq!((measures.routed, measures.corrected), (1, 1), "{measures:?}");
    let told: Vec<String> = crate::agent_traces::list(&state, 100)
        .unwrap()
        .iter()
        .filter(|trace| trace["kind"] == "mission")
        .map(|trace| trace["text"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(told[0].contains("par l’aiguilleur"), "{told:?}");
    assert!(!told[1].contains("par l’aiguilleur"), "Alfred a choisi : {told:?}");
}

fn journal_of(state: &AppState) -> Vec<Value> {
    journal::read(state, &json!({})).unwrap()["entries"].as_array().unwrap().clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_journal_follows_a_request_sent_alone_then_corrected() {
    let (state, _dir) = with_agents();
    teach(&state);
    fit(&state, pastille::ID).unwrap();
    sent_alone(&state, "Lis les mails de Nina").await;
    let line = journal_of(&state).remove(0);
    assert_eq!((line["status"].as_str(), line["proposed"]["name"].as_str()), (Some("solo"), Some("Mails")), "{line}");
    assert_eq!((&line["choice"], &line["same"], &line["turn"]), (&Value::Null, &Value::Null, &Value::Null), "personne ne l’a vérifiée : {line}");
    assert_eq!(line["solo"], json!({ "count": 1, "corrected": 0 }));
    let traces = crate::agent_traces::list(&state, 100).unwrap();
    assert!(traces.iter().any(|trace| trace["id"] == line["trace"] && trace["kind"] == "mission"), "{line}");

    pastille::correct_by_tool(&state, "c-alfred", &json!({ "text": "Lis les mails de Nina", "choice": "agenda" })).unwrap();
    let line = journal_of(&state).remove(0);
    assert_eq!((line["correction"]["by"]["name"].as_str(), line["correction"]["to"][0]["name"].as_str()), (Some("Alfred"), Some("Agenda")), "{line}");
    assert_eq!((&line["same"], &line["weight"], &line["example"]), (&json!(false), &json!(3.0), &json!("kept")));
    assert_eq!((&line["rate"], &line["solo"]), (&json!({ "same": 0, "of": 1 }), &json!({ "count": 1, "corrected": 1 })));
    fit(&state, pastille::ID).unwrap();
    assert_eq!(journal_of(&state)[0]["example"], "learned", "l’apprentissage l’a pris");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_journal_says_when_the_router_trains_or_has_no_model() {
    let text = "Lis mes mails de mardi";
    for (state, _dir, status) in [with_agents(), agents_only()].into_iter().zip(["training", "missing"]).map(|((state, dir), status)| (state, dir, status)) {
        let said = crate::pill::questions::Said { words: Some(text.into()), mockup: None };
        let send = crate::pill::send(&state, 1, None, text.into(), None, vec![], said);
        let reply = json!({ "conversation": "c-alfred", "status": "done", "text": "C’est confié à Mails." });
        let inside = state.clone();
        let (_, seen) = tokio::join!(send, shell(&state, vec![reply], move |request| {
            confides(&inside, request["conversation"].as_str().unwrap(), "mails", None);
        }));
        let line = journal_of(&state).remove(0);
        assert_eq!(line["status"], status, "{line}");
        assert_eq!(line["turn"], format!("pill-{}", seen[0]["requestId"].as_str().unwrap()), "la ligne va sous ce message");
        assert_eq!((line["choice"].as_str(), line["example"].as_str(), line["chosen"][0]["name"].as_str()), (Some("mails"), Some("kept"), Some("Mails")));
        assert_eq!(line["proposed"].is_null(), status == "missing", "sans modèle, rien n’est proposé ni compté : {line}");
        assert_eq!(line["rate"]["of"], json!(if status == "missing" { 0 } else { 1 }));
        assert_eq!(line["error"], Value::Null, "un modèle absent n’est pas une panne");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_reading_completes_its_line_later() {
    let (state, _dir) = with_agents();
    model::tests::set_fake(
        &state,
        Arc::new(|text, question| {
            std::thread::sleep(WAIT + Duration::from_millis(600));
            Ok(fake_read(text, question))
        }),
    );
    assert!(pastille::route(&state, "Lis mes mails de mai", None).await.target.is_none());
    let line = journal_of(&state).remove(0);
    assert_eq!((&line["status"], &line["proposed"]), (&json!("slow"), &Value::Null));
    let started = Instant::now();
    while journal_of(&state)[0]["proposed"].is_null() && started.elapsed() < Duration::from_secs(10) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let line = journal_of(&state).remove(0);
    assert!(line["proposed"]["id"].is_string() && line["confidence"].is_number(), "{line}");
    assert_eq!(line["status"], "slow", "elle est restée trop lente");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_broken_reading_is_said_in_the_line() {
    let (state, _dir) = with_agents();
    model::tests::set_fake(&state, Arc::new(|_, _| Err(AppError::new("lecture interrompue"))));
    assert!(pastille::route(&state, "Lis mes mails de juin", None).await.target.is_none());
    let line = journal_of(&state).remove(0);
    assert_eq!((line["status"].as_str(), line["error"].as_str()), (Some("failed"), Some("lecture interrompue")));
}

/// Des mots dits devant une question de la veille partent par l’aiguilleur, avec la consigne (AP-117). L’agent qui les
/// reçoit traite la demande, ou dit qu’ils répondent à la question : Alfred transmet alors à celui qui l’a posée. Le
/// même chemin pour les trois harnais, et sans modèle.
#[tokio::test(flavor = "multi_thread")]
async fn words_said_before_an_old_question_are_routed_then_sorted_by_the_agent() {
    for (provider, routed) in [("claude", true), ("codex", true), ("opencode", true), ("claude", false)] {
        let (state, _dir) = if routed { with_agents() } else { agents_only() };
        let card = json!({ "id": "mails", "name": "Mails", "mission": "Lit, trie et rédige mes mails.", "instructions": "Lis.", "skills": [], "provider": provider, "existing": true });
        crate::agent_roster::save_by_user(&state, &card).unwrap();
        if routed {
            teach(&state);
            fit(&state, pastille::ID).unwrap();
        }
        for (text, gesture) in [("Lis les mails de Paul", None), ("Pour les mails : la deuxième", Some(json!({ "gesture": "choisir", "target": "2" })))] {
            let id = format!("vieille-{provider}-{routed}-{}", gesture.is_some());
            let asker = format!("fil-{id}");
            let args = json!({ "question": "Quel jour ?", "choices": ["Mardi", "Jeudi"] });
            let mut question = crate::pill::questions::parse(&args, &asker, "Agenda", 1).unwrap();
            question.id = id.clone();
            let context = crate::pill::lessons::left_since_yesterday(question, text);
            let said = crate::pill::questions::Said { words: Some(text.into()), mockup: None };
            let send = crate::pill::send(&state, 1, None, text.into(), None, vec![context], said);
            let done = |conversation: &str| json!({ "conversation": conversation, "status": "done", "text": "" });
            let mut replies = vec![done(if routed { "c-mails" } else { "c-alfred" })];
            replies.extend(gesture.iter().map(|_| done(&asker)));
            let (inside, told) = (state.clone(), gesture.clone());
            let (_, seen) = tokio::join!(send, shell(&state, replies, move |request| {
                let Some(gesture) = told.as_ref().filter(|_| request["said"] == text && request["conversation"] != json!(asker)) else { return };
                let used = if routed {
                    crate::agent_roster::bind(&inside, "c-mails", "mails").unwrap();
                    "c-mails"
                } else {
                    request["conversation"].as_str().unwrap()
                };
                let call = crate::agent_tools::run_tool(&inside, used, "pill_gesture", gesture);
                let told = tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(call)).unwrap();
                assert!(told["next"].as_str().unwrap().contains("transmet la réponse à Agenda"), "{told}");
            }));
            assert_eq!((seen[0]["conversation"] == "agent:mails", seen[0]["said"].as_str()), (routed, Some(text)), "{provider} : {}", seen[0]);
            let rule = seen[0]["contexts"].to_string();
            assert!(rule.contains("Vieille question en attente") && rule.contains("1. Mardi ; 2. Jeudi"), "{rule}");
            // La leçon s’écrit en arrière-plan (`learn_later`) : sur un poste chargé, elle arrive après la réponse.
            let asked = Instant::now();
            let learned = loop {
                let gestures = store(&state, gestes::ID).unwrap().examples().unwrap();
                match gestures.into_iter().find(|example| example.text == text) {
                    Some(example) => break example,
                    None => assert!(asked.elapsed() < Duration::from_secs(10), "{provider} : rien d’appris de « {text} »"),
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            };
            if gesture.is_some() {
                assert_eq!(seen[1]["conversation"], json!(format!("fil-{id}")), "la réponse va à celui qui a demandé : {}", seen[1]);
                assert!(seen[1]["text"].as_str().unwrap().contains("« Jeudi »"), "{}", seen[1]);
                assert_eq!(learned.label, "choisir");
            } else {
                assert_eq!(learned.label, "autre");
                assert!(crate::pill::queued(&id).is_some(), "la question attend, intacte");
            }
            crate::pill::queued(&id);
        }
    }
}

/// La même phrase, dite dans la conversation en continu.
async fn said_live(state: &Arc<AppState>, text: &str) -> AppResult<Option<String>> {
    let said = crate::pill::questions::Said { words: Some(text.into()), mockup: None };
    crate::pill::live_send(state, None, text.into(), None, vec![], said).await
}

/// La conversation en continu passe par l’aiguilleur comme une dictée (AP-120) : sûr, il confie seul et le micro se
/// rouvre sans attendre l’agent. Pareil pour les trois harnais.
#[tokio::test(flavor = "multi_thread")]
async fn a_live_sentence_goes_straight_to_the_agent_and_the_microphone_reopens() {
    for provider in ["claude", "codex", "opencode"] {
        let (state, _dir) = with_agents();
        let card = json!({ "id": "mails", "name": "Mails", "mission": "Lit, trie et rédige mes mails.", "instructions": "Lis.", "skills": [], "provider": provider, "existing": true });
        crate::agent_roster::save_by_user(&state, &card).unwrap();
        teach(&state);
        fit(&state, pastille::ID).unwrap();
        let text = "Lis les mails de Paul";
        // Personne n’a encore répondu à l’agent : la phrase est pourtant finie pour la conversation.
        assert_eq!(said_live(&state, text).await.unwrap(), None, "{provider}");
        let seen = shell(&state, vec![json!({ "conversation": "c-mails", "status": "done", "text": "Paul t’a écrit." })], |_| {}).await;
        assert_eq!((&seen[0]["conversation"], &seen[0]["said"]), (&json!("agent:mails"), &json!(text)), "{provider}");
        let line = journal_of(&state).remove(0);
        assert_eq!((&line["status"], &line["text"]), (&json!("solo"), &json!(text)), "{line}");
        let measures = store(&state, pastille::ID).unwrap().measures();
        assert_eq!((measures.routed, measures.sure), (1, 1), "{measures:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_live_sentence_left_to_alfred_is_answered_and_learned() {
    let (state, _dir) = with_agents();
    let text = "Lis mes mails de jeudi";
    let reply = json!({ "conversation": "c-alfred", "status": "done", "text": "C’est confié à Mails." });
    let inside = state.clone();
    let (_, seen) = tokio::join!(said_live(&state, text), shell(&state, vec![reply], move |request| {
        confides(&inside, request["conversation"].as_str().unwrap(), "mails", None);
    }));
    assert_eq!(seen[0]["pastille"], true, "{}", seen[0]);
    let line = journal_of(&state).remove(0);
    assert_eq!(line["turn"], format!("pill-{}", seen[0]["requestId"].as_str().unwrap()), "la ligne va sous ce message");
    let learned = examples(&state);
    assert_eq!(learned.iter().map(|example| (example.text.as_str(), example.label.as_str())).collect::<Vec<_>>(), [(text, "mails")]);
    assert_eq!(store(&state, pastille::ID).unwrap().measures().unsure, 1);
}

/// La conversation s’arrête pendant qu’Alfred travaille : son choix s’apprend quand même.
#[tokio::test(flavor = "multi_thread")]
async fn a_live_conversation_that_ends_early_still_learns() {
    let (state, _dir) = with_agents();
    let text = "Lis mes mails de vendredi";
    let left = tokio::time::timeout(Duration::from_millis(600), said_live(&state, text)).await;
    assert!(left.is_err(), "personne n’a encore répondu");
    let reply = json!({ "conversation": "c-alfred", "status": "done", "text": "C’est confié à Mails." });
    let inside = state.clone();
    let seen = shell(&state, vec![reply], move |request| {
        confides(&inside, request["conversation"].as_str().unwrap(), "mails", None);
    })
    .await;
    assert_eq!(seen.len(), 1, "la demande était bien partie");
    let started = Instant::now();
    while examples(&state).is_empty() && started.elapsed() < Duration::from_secs(5) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(examples(&state)[0].label, "mails");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_live_sentence_never_waits_for_a_model_that_does_not_answer() {
    let (state, _dir) = with_agents();
    model::tests::set_fake(
        &state,
        Arc::new(|text, question| {
            std::thread::sleep(Duration::from_secs(4));
            Ok(fake_read(text, question))
        }),
    );
    let started = Instant::now();
    let reply = json!({ "conversation": "c-alfred", "status": "done", "text": "Voilà." });
    let (answer, seen) = tokio::join!(said_live(&state, "Lis mes mails de samedi"), shell(&state, vec![reply], |_| {}));
    assert!(answer.is_ok() && seen[0]["pastille"] == true);
    assert!(started.elapsed() < Duration::from_millis(3000), "{:?}", started.elapsed());
    assert_eq!(store(&state, pastille::ID).unwrap().measures().slow, 1);
}

/// L’agent dit que ce n’est pas pour lui : Alfred reprend la phrase, avec la consigne vocale, et son choix corrige.
#[tokio::test(flavor = "multi_thread")]
async fn a_live_sentence_returned_by_the_agent_goes_to_alfred() {
    let (state, _dir) = with_agents();
    teach(&state);
    fit(&state, pastille::ID).unwrap();
    let text = "Lis les mails de la réunion";
    assert_eq!(said_live(&state, text).await.unwrap(), None);
    let replies = vec![
        json!({ "conversation": "c-mails", "status": "done", "text": "" }),
        json!({ "conversation": "c-alfred", "status": "done", "text": "C’est confié à Agenda." }),
    ];
    let inside = state.clone();
    let seen = shell(&state, replies, move |request| {
        if request["conversation"] == "agent:mails" {
            crate::agent_roster::bind(&inside, "c-mails", "mails").unwrap();
            pastille::reroute(&inside, "c-mails").unwrap();
        } else {
            confides(&inside, request["conversation"].as_str().unwrap(), "agenda", None);
        }
    })
    .await;
    assert_eq!(seen[1]["pastille"], true);
    let started = Instant::now();
    let corrected = || examples(&state).into_iter().find(|example| example.text == text);
    while corrected().is_none() && started.elapsed() < Duration::from_secs(5) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let corrected = corrected().unwrap();
    assert_eq!((corrected.label.as_str(), corrected.source), ("agenda", Source::Correction));
}

/// Les mots lus pendant le silence qui finit la phrase ne se relisent pas : la décision est déjà prête.
#[tokio::test(flavor = "multi_thread")]
async fn words_read_ahead_are_not_read_twice() {
    let (state, _dir) = with_agents();
    let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = reads.clone();
    model::tests::set_fake(
        &state,
        Arc::new(move |text, question| {
            counted.fetch_add(1, Ordering::SeqCst);
            Ok(fake_read(text, question))
        }),
    );
    let text = "Lis les mails de Zoé";
    read_ahead(&state, pastille::ID, text).unwrap();
    read_ahead(&state, pastille::ID, text).unwrap();
    let measures = store(&state, pastille::ID).unwrap().measures();
    assert_eq!((reads.load(Ordering::SeqCst), measures.reads), (1, 0), "lu une fois, rien de compté");
    pastille::route(&state, text, None).await;
    assert_eq!(reads.load(Ordering::SeqCst), 1, "la vraie demande prend la lecture d’avance");
    assert_eq!(store(&state, pastille::ID).unwrap().measures().reads, 1);
    pastille::route(&state, "Lis les mails de Zoé et de Léa", None).await;
    assert_eq!(reads.load(Ordering::SeqCst), 2, "d’autres mots se lisent");
}

/// « Et l’autre ? » ne dit pas de quoi elle parle : elle va à l’agent qui vient de parler, sinon à Alfred (AP-127). Qui
/// vient de parler : `pill/exchange.rs`.
#[tokio::test(flavor = "multi_thread")]
async fn a_follow_up_goes_to_the_agent_that_just_spoke_otherwise_to_alfred() {
    let (state, _dir) = with_agents();
    teach(&state);
    fit(&state, pastille::ID).unwrap();
    let mails = || Some(pastille::Target { id: "mails".into(), name: "Mails".into() });
    let text = "Et la suivante ?";
    let known = examples(&state).len();

    let routed = pastille::route(&state, text, mails()).await;
    assert_eq!((routed.target.clone(), routed.follows, routed.by()), (mails(), true, pastille::By::Follow), "Mails vient de parler");
    assert!(pastille::routed_context(routed.by())["text"].as_str().unwrap().contains("la suite de ce que tu viens de dire"));
    let routed = pastille::route(&state, text, None).await;
    assert_eq!((routed.target, routed.follows), (None, true), "personne : Alfred, qui a le contexte");

    // Alfred la confie à un agent : ce choix dépend de l’échange, pas des mots. Rien ne s’en apprend.
    pastille::sent_to_alfred("c-suite", &routed.request, text, now_ms(), false);
    pastille::entrusted(&state, "c-suite", "agenda", None, None);
    pastille::alfred_finished(&state, "c-suite", &routed.request, "c-suite", true);
    assert_eq!(examples(&state).len(), known);

    // Une vraie demande va à son agent, même si un autre vient de parler ; une question générale, à Alfred.
    let routed = pastille::route(&state, "Mon agenda de mardi", mails()).await;
    assert_eq!((routed.target.map(|target| target.id), routed.follows), (Some("agenda".into()), false));
    let routed = pastille::route(&state, "Une blague, vite", mails()).await;
    assert_eq!((routed.target, routed.follows), (None, false));

    let lines = journal_of(&state);
    let mut follows: Vec<(bool, &str, &str)> = lines
        .iter()
        .filter(|line| line["text"] == text)
        .map(|line| (line["follows"] == true, line["status"].as_str().unwrap(), line["proposed"]["id"].as_str().unwrap()))
        .collect();
    follows.sort_unstable();
    assert_eq!(follows, [(true, "alfred", "alfred"), (true, "solo", "mails")]);

    // Alfred peut dire qu’une phrase mal lue était une suite.
    pastille::route(&state, "Une blague, vite", None).await;
    pastille::correct_by_tool(&state, "c-suite", &json!({ "text": "Une blague, vite", "choice": pastille::FOLLOWS })).unwrap();
    assert!(examples(&state).iter().any(|example| example.label == pastille::FOLLOWS));
}

/// Les mêmes exemples, arrivés dans un autre ordre, donnent la même tête et la même ligne.
#[tokio::test(flavor = "multi_thread")]
async fn the_order_of_the_examples_changes_nothing() {
    let taught = |backwards: bool| {
        let (state, dir) = with_agents();
        let mut all = vec![("Lis mes mails", "mails"), ("Mon agenda demain", "agenda"), ("Bonjour", "alfred"), ("Trie mes mails du jour", "mails"), ("Réunion avec Paul vendredi", "agenda")];
        if backwards {
            all.reverse();
        }
        for (text, label) in all {
            learn(&state, pastille::ID, text, label, Source::Alfred).unwrap();
        }
        fit(&state, pastille::ID).unwrap();
        let trained = trained(&state, pastille::ID).unwrap().unwrap();
        (trained.head.clone(), trained.calibration.clone(), dir)
    };
    let ((head, calibration, _a), (other, same, _b)) = (taught(false), taught(true));
    assert!(head.is_some() && head == other);
    assert!(calibration.as_ref().is_some_and(|calibration| calibration.line.is_some()) && calibration == same);
}

// ---------------------------------------------------------------------------------------------------------------
// AP-141 : plusieurs demandes à la fois, corrections sans doublon, sujet en main.
// ---------------------------------------------------------------------------------------------------------------

/// Alfred confie par son vrai outil, avec ou sans l’identifiant de la demande.
fn confides(state: &AppState, conversation: &str, agent: &str, request: Option<&str>) -> Value {
    let mut args = json!({ "agent": agent, "mission": "Fais-le." });
    if let Some(request) = request {
        args["request"] = json!(request);
    }
    let sent = crate::agent_roster::send_to_agent(state, conversation, &args).unwrap();
    crate::pill::activities::forget_delegation(conversation);
    sent
}

/// Deux demandes prises par le même tour d’Alfred : `during` agit quand les deux attendent. Reçoit la conversation
/// d’Alfred et les identifiants courts des deux demandes.
async fn two_in_one_turn(state: &Arc<AppState>, first: &str, second: &str, during: impl Fn(&str, &[String])) {
    let send = |text: &str| {
        let said = crate::pill::questions::Said { words: Some(text.into()), mockup: None };
        crate::pill::send(state, 1, None, text.into(), None, vec![], said)
    };
    let waiting = |count: usize| async move {
        let started = Instant::now();
        while state.waiting_ui(crate::pill::AGENT_REQUEST).len() < count && started.elapsed() < Duration::from_secs(10) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        state.waiting_ui(crate::pill::AGENT_REQUEST)
    };
    let later = async {
        waiting(1).await;
        send(second).await;
    };
    let shell = async {
        let requests = waiting(2).await;
        assert_eq!(requests.len(), 2, "les deux demandes sont chez Alfred");
        let ids: Vec<String> = journal_of(state).iter().map(|line| line["id"].as_str().unwrap()[..8].to_string()).collect();
        during(requests[0]["conversation"].as_str().unwrap(), &ids);
        for request in &requests {
            let reply = json!({ "conversation": request["conversation"], "status": "done", "text": "Vu." });
            state.resolve_ui(request["requestId"].as_str().unwrap(), Ok(reply)).unwrap();
        }
    };
    tokio::join!(send(first), later, shell);
}

fn learned_pairs(state: &AppState) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> = examples(state).into_iter().map(|example| (example.text, example.label)).collect();
    pairs.sort();
    pairs
}

fn pair(text: &str, label: &str) -> (String, String) {
    (text.to_string(), label.to_string())
}

#[tokio::test(flavor = "multi_thread")]
async fn two_requests_in_one_turn_each_keep_their_own_choice() {
    let (state, _dir) = with_agents();
    two_in_one_turn(&state, "Range mes mails", "Raconte la suite du conte", |conversation, ids| {
        confides(&state, conversation, "mails", Some(&ids[0]));
    })
    .await;
    assert_eq!(learned_pairs(&state), [pair("Raconte la suite du conte", "alfred"), pair("Range mes mails", "mails")]);
    let lines = journal_of(&state);
    assert_eq!((lines[0]["choice"].as_str(), lines[1]["choice"].as_str()), (Some("mails"), Some("alfred")), "{lines:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mission_of_no_known_request_teaches_nothing() {
    let (state, _dir) = with_agents();
    two_in_one_turn(&state, "Vide la corbeille", "Raconte la suite du conte", |conversation, _| {
        confides(&state, conversation, "mails", None);
    })
    .await;
    assert_eq!(learned_pairs(&state), [], "on ne sait pas à quelle demande elle revient");
    let lines = journal_of(&state);
    assert_eq!((&lines[0]["choice"], &lines[1]["choice"]), (&Value::Null, &Value::Null), "{lines:?}");
    // La mission est peut-être partie pour cette demande : une correction vers Mails ne la renvoie pas.
    let done = pastille::correct_by_tool(&state, "c-alfred", &json!({ "text": "Vide la corbeille", "choice": "mails" })).unwrap();
    assert_eq!((&done["learned"], &done["sent"]), (&json!(true), &json!(false)), "{done}");
    assert!(done["next"].as_str().unwrap().contains("send_to_agent"), "{done}");
    assert!(state.waiting_ui(crate::pill::AGENT_REQUEST).is_empty() && crate::pill::arrows::of("Vide la corbeille").is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_correction_does_not_send_again_what_alfred_already_confided() {
    let (state, _dir) = with_agents();
    let text = "Range mes mails de lundi";
    let said = crate::pill::questions::Said { words: Some(text.into()), mockup: None };
    let send = crate::pill::send(&state, 1, None, text.into(), None, vec![], said);
    let reply = json!({ "conversation": "c-alfred", "status": "done", "text": "C’est confié à Mails." });
    let inside = state.clone();
    tokio::join!(send, shell(&state, vec![reply], move |request| {
        confides(&inside, request["conversation"].as_str().unwrap(), "mails", None);
    }));
    assert_eq!(learned_pairs(&state), [pair(text, "mails")], "une seule demande : la mission est la sienne");
    let done = pastille::correct_by_tool(&state, "c-alfred", &json!({ "text": text, "choice": "mails" })).unwrap();
    assert_eq!((&done["learned"], &done["sent"]), (&json!(true), &json!(false)), "{done}");
    assert!(done["next"].as_str().unwrap().contains("a déjà"), "{done}");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(state.waiting_ui(crate::pill::AGENT_REQUEST).is_empty(), "aucun second envoi");
    assert!(crate::pill::arrows::of(text).is_empty(), "la flèche ne change pas");
    assert_eq!(examples(&state)[0].source, Source::Correction, "la correction est apprise");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_correction_to_another_agent_sends_once() {
    let (state, _dir) = with_agents();
    teach(&state);
    fit(&state, pastille::ID).unwrap();
    let text = "Lis les mails de Basile";
    sent_alone(&state, text).await;
    let same = pastille::correct_by_tool(&state, "c-alfred", &json!({ "text": text, "choice": "mails" })).unwrap();
    assert_eq!(same["sent"], false, "Mails l’a : {same}");
    let done = pastille::correct_by_tool(&state, "c-alfred", &json!({ "text": text, "choice": "agenda" })).unwrap();
    assert_eq!(done["sent"], true, "{done}");
    let again = pastille::correct_by_tool(&state, "c-alfred", &json!({ "text": text, "choice": "agenda" })).unwrap();
    assert_eq!((&again["learned"], &again["sent"]), (&json!(true), &json!(false)), "{again}");
    let seen = shell(&state, vec![json!({ "conversation": "c-agenda", "status": "done", "text": "Fait." })], |_| {}).await;
    assert_eq!(seen[0]["conversation"], "agent:agenda");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(state.waiting_ui(crate::pill::AGENT_REQUEST).is_empty(), "un seul envoi");
    // Un renvoi note la flèche deux fois : tout de suite, puis au départ.
    assert_eq!(crate::pill::arrows::of(text), [Some("mails".into()), Some("agenda".into()), Some("agenda".into())]);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_request_never_stops_the_mission() {
    let (state, _dir) = with_agents();
    let text = "Range mes mails de mercredi";
    let said = crate::pill::questions::Said { words: Some(text.into()), mockup: None };
    let send = crate::pill::send(&state, 1, None, text.into(), None, vec![], said);
    let reply = json!({ "conversation": "c-alfred", "status": "done", "text": "C’est confié à Mails." });
    let inside = state.clone();
    let (_, seen) = tokio::join!(send, shell(&state, vec![reply], move |request| {
        let sent = confides(&inside, request["conversation"].as_str().unwrap(), "mails", Some("inconnu0"));
        assert!(sent["hint"].as_str().unwrap().contains("inconnu0"), "{sent}");
    }));
    let id = journal_of(&state)[0]["id"].as_str().unwrap()[..8].to_string();
    assert!(seen[0]["contexts"].to_string().contains(&format!("--request {id}")), "Alfred reçoit l’identifiant : {}", seen[0]["contexts"]);
    assert_eq!(learned_pairs(&state), [pair(text, "mails")]);
}

/// Une demande que Laya laisse à Alfred, et qu’il confie ou mène seul.
async fn through_alfred(state: &Arc<AppState>, text: &str, agents: &[&str]) {
    let said = crate::pill::questions::Said { words: Some(text.into()), mockup: None };
    let send = crate::pill::send(state, 1, None, text.into(), None, vec![], said);
    let reply = json!({ "conversation": "c-alfred", "status": "done", "text": "C’est confié." });
    let (inside, agents) = (state.clone(), agents.iter().map(|agent| agent.to_string()).collect::<Vec<_>>());
    let (_, seen) = tokio::join!(send, shell(state, vec![reply], move |request| {
        for agent in &agents {
            confides(&inside, request["conversation"].as_str().unwrap(), agent, None);
        }
    }));
    assert_eq!(seen[0]["pastille"], true, "chez Alfred : {}", seen[0]);
}

/// Où part « Et la suivante ? », lue comme une suite sûre.
async fn follow_up(state: &Arc<AppState>, speaking: Option<&str>) -> Option<String> {
    let speaking = speaking.map(|id| pastille::Target { id: id.into(), name: id.into() });
    let routed = pastille::route(state, "Et la suivante ?", speaking).await;
    assert!(routed.follows, "une suite sûre");
    routed.target.map(|target| target.id)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_follow_up_goes_to_the_agent_that_holds_the_subject() {
    let (state, _dir) = with_agents();
    teach(&state);
    fit(&state, pastille::ID).unwrap();
    let agenda = Some("agenda".to_string());
    assert_eq!(follow_up(&state, None).await, None, "aucun sujet");

    // Alfred confie, puis dit « c’est confié » : la suite va à l’agent.
    through_alfred(&state, "Une blague, vite", &["agenda"]).await;
    assert_eq!(follow_up(&state, None).await, agenda);
    assert_eq!(follow_up(&state, Some("mails")).await, Some("mails".into()), "celui qui vient de parler garde la priorité");

    // Une suite qu’Alfred traite lui-même n’efface rien.
    let routed = pastille::route(&state, "Et la précédente ?", None).await;
    pastille::sent_to_alfred("c-sujet", &routed.request, "Et la précédente ?", now_ms(), false);
    pastille::alfred_finished(&state, "c-sujet", &routed.request, "c-sujet", true);
    assert_eq!(follow_up(&state, None).await, agenda);
    // Dix minutes au plus.
    pastille::age_subject(&state, 11 * 60 * 1000);
    assert_eq!(follow_up(&state, None).await, None, "trop vieux");

    // Alfred répond seul à une nouvelle demande : le sujet est parti.
    through_alfred(&state, "Une blague, vite", &["agenda"]).await;
    through_alfred(&state, "Quelle heure est-il ?", &[]).await;
    assert_eq!(follow_up(&state, None).await, None);

    // Une demande pour plusieurs agents l’efface aussi.
    through_alfred(&state, "Une blague, vite", &["agenda", "mails"]).await;
    assert_eq!(follow_up(&state, None).await, None);

    // La route seule et la correction prennent le sujet en main.
    sent_alone(&state, "Lis les mails de Noé").await;
    assert_eq!(follow_up(&state, None).await, Some("mails".into()));
    pastille::correct_by_tool(&state, "c-alfred", &json!({ "text": "Lis les mails de Noé", "choice": "agenda" })).unwrap();
    shell(&state, vec![json!({ "conversation": "c-agenda", "status": "done", "text": "Fait." })], |_| {}).await;
    assert_eq!(follow_up(&state, None).await, agenda);

    // L’agent n’existe plus.
    crate::agent_roster::remove(&state, "agenda").unwrap();
    fit(&state, pastille::ID).unwrap();
    assert_eq!(follow_up(&state, None).await, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_shown_threshold_is_the_line_that_decides() {
    let (state, _dir) = with_agents();
    teach(&state);
    fit(&state, pastille::ID).unwrap();
    let calibration = list(&state).unwrap()["decisions"][0]["calibration"].clone();
    assert!(calibration["line"].as_f64().is_some(), "{calibration}");
    assert!(calibration.get("threshold").is_none() && calibration.get("bandReachable").is_none(), "{calibration}");
}

/// Le poids du sujet en main passe par la vraie décision : la ligne du journal le marque, la réponse publique ne change pas.
#[tokio::test(flavor = "multi_thread")]
async fn a_request_weighed_by_the_subject_is_marked_in_the_journal() {
    let (state, _dir) = with_agents();
    teach(&state);
    fit(&state, pastille::ID).unwrap();
    let decided = decide(&state, pastille::ID, "Une blague, vite").unwrap();
    let read = decided.weighable.as_ref().unwrap();
    assert_eq!((read.near.len(), read.probs.len()), (read.labels.len(), read.labels.len()), "les voisins de chaque choix");
    assert!(serde_json::to_value(&decided).unwrap().get("weighable").is_none(), "rien de plus dans la réponse");

    pastille::route(&state, "Une blague, vite", None).await;
    assert_eq!(journal_of(&state).pop().unwrap()["subjectWeight"], false, "aucun sujet");
    sent_alone(&state, "Lis les mails de Ferdinand").await;
    pastille::route(&state, "Une blague, vite", None).await;
    let line = journal_of(&state).pop().unwrap();
    assert_eq!(line["subjectWeight"], true, "{line}");
    let after = pastille::weigh(&decided, "mails").unwrap();
    assert_eq!((line["confidence"].as_f64(), line["proposed"]["id"].as_str()), (Some(after.confidence), Some(after.choice.as_str())), "{line}");
}
