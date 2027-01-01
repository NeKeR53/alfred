//! Le portage comparé au paquet Python (vegaml 0.20.8, laya 0.6.0) : `golden.json`, écrit par ce paquet.
//!
//! - La tête et la calibration, sur des données tirées d’un générateur simple refait ici : toujours lancés.
//! - Le lecteur et le moteur sur trois demandes : il leur faut le modèle (`ALFRED_LAYA_GGUF`, le fichier GGUF du
//!   lecteur ; `ALFRED_LAYA_ENGINE`, le dossier de vega-U), lancés à la main (`--ignored`).
//! - Le banc de l’annexe A (`docs/analyse-decision-rapide.md`) : apprentissage sur 72 exemples, mesure sur 54 demandes.

use serde_json::Value;

use std::collections::HashMap;

use super::decide::decide;
use super::fit::{fit, fit_drawn};
use super::store::Store;
use super::tools::write;
use super::*;
use crate::kernel::state::AppState;

fn golden() -> Value {
    serde_json::from_str(include_str!("golden.json")).unwrap()
}

/// Le générateur des données de référence (`golden.py`).
fn lcg(seed: &mut u64, n: usize) -> Vec<f64> {
    (0..n)
        .map(|_| {
            *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (*seed >> 33) as f64 / (1u64 << 31) as f64 - 0.5
        })
        .collect()
}

#[test]
fn the_head_predicts_like_vegaml() {
    let golden = golden();
    let labels: Vec<String> = ["a", "b", "c"].iter().map(|label| label.to_string()).collect();
    let mut seed = 7;
    let mut x = Vec::new();
    let mut y = Vec::new();
    for i in 0..48 {
        let row = lcg(&mut seed, 96);
        x.push(row.iter().enumerate().map(|(j, v)| (v + if j / 32 == i % 3 { 1.0 } else { 0.0 }) as f32).collect::<Vec<f32>>());
        y.push(i % 3);
    }
    let head = head::Head::fit(&labels, &x, &y, &vec![1.0; x.len()]).unwrap();
    assert_eq!(head.axes as u64, golden["head"]["axes"].as_u64().unwrap());
    for i in 0..6 {
        let row = lcg(&mut seed, 96);
        let probe: Vec<f32> = row.iter().enumerate().map(|(j, v)| (0.5 * v + if j / 32 == i % 3 { 1.0 } else { 0.0 }) as f32).collect();
        let probs = head.predict(&probe).unwrap();
        for (k, want) in golden["head"]["probabilities"][i].as_array().unwrap().iter().enumerate() {
            let want = want.as_f64().unwrap();
            assert!((probs[k] - want).abs() < 2e-3, "sonde {i}, option {k} : {} au lieu de {want}", probs[k]);
        }
    }
}

#[test]
fn the_calibration_matches_vegaml() {
    let golden = &golden()["calibration"];
    let mut seed = 11;
    let rows: Vec<(Vec<f64>, usize)> = (0..40)
        .map(|i| {
            let raw = lcg(&mut seed, 4);
            let gold = i % 4;
            let mut logits: Vec<f64> = raw.iter().map(|v| 3.0 * v).collect();
            logits[gold] += if i % 5 != 0 { 1.5 } else { -0.5 };
            let peak = logits.iter().copied().fold(f64::MIN, f64::max);
            let z: Vec<f64> = logits.iter().map(|l| (l - peak).exp()).collect();
            let sum: f64 = z.iter().sum();
            (z.iter().map(|v| v / sum).collect(), gold)
        })
        .collect();
    let labels: Vec<String> = ["w", "x", "y", "z"].iter().map(|label| label.to_string()).collect();
    let calibration = calibrate::calibrate(&labels, &rows).unwrap();
    assert_eq!(calibration.temperature, golden["temperature"].as_f64().unwrap());
    let close = |got: f64, key: &str| assert!((got - golden[key].as_f64().unwrap()).abs() < 1e-5, "{key} : {got} au lieu de {}", golden[key]);
    close(calibration.qhat, "qhat");
    close(calibration.ece_before, "ece_before");
    close(calibration.ece_after, "ece_after");
    close(calibration.band.threshold, "threshold");
    assert_eq!(calibration.band.reachable, golden["reachable"].as_bool().unwrap());
}

fn laya() -> Option<model::Laya> {
    let gguf = std::env::var("ALFRED_LAYA_GGUF").ok()?;
    let engine = std::env::var("ALFRED_LAYA_ENGINE").ok()?;
    Some(model::Laya::load(gguf.as_ref(), engine.as_ref(), std::env::var("ALFRED_LAYA_CPU").is_ok()).unwrap())
}

fn question(golden: &Value) -> vega::Question {
    let options: Vec<(String, String)> = ["mails", "agenda", "tickets", "code", "famille", "maison", "documents", "alfred"]
        .iter()
        .map(|id| (id.to_string(), golden["criteria"][id].as_str().unwrap().to_string()))
        .collect();
    vega::Question::choice(golden["instructions"].as_str().unwrap(), &options)
}

/// Le lecteur (jetons, traits) et le moteur rendent ce que rend le paquet Python. En BF16, les traits sont identiques
/// au millième ; en Q8_0, à quelques pour cent.
#[test]
#[ignore]
fn the_reader_and_the_engine_match_vegaml() {
    let Some(mut laya) = laya() else { panic!("ALFRED_LAYA_GGUF et ALFRED_LAYA_ENGINE") };
    let golden = golden();
    let question = question(&golden);
    for sample in golden["samples"].as_array().unwrap() {
        let text = sample["text"].as_str().unwrap();
        let read = laya.read(text, &question).unwrap();
        assert_eq!(read.tokens, sample["ids"].as_array().unwrap().len(), "jetons de « {text} »");
        for (block, want) in sample["item_norms"].as_array().unwrap().iter().enumerate() {
            let got = read.features[block * 1024..(block + 1) * 1024].iter().map(|v| f64::from(*v).powi(2)).sum::<f64>().sqrt();
            let want = want.as_f64().unwrap();
            assert!((got - want).abs() / want < 0.03, "« {text} », bloc {block} : norme {got:.3} au lieu de {want:.3}");
        }
        let labels = ["mails", "agenda", "tickets", "code", "famille", "maison", "documents", "alfred"];
        let diff = labels.iter().enumerate().map(|(i, label)| (read.engine.probs[i] - sample["engine"]["probs"][label].as_f64().unwrap()).abs()).fold(0.0, f64::max);
        println!("« {text} » : {} jetons, écart du moteur {diff:.4}, {} ms", read.tokens, read.ms);
        assert!(diff < 0.05, "« {text} » : écart du moteur {diff}");
        assert_eq!(read.engine.abstain, sample["engine"]["abstain"].as_bool().unwrap());
    }
}

/// Banc de l’annexe A : 7 agents, 72 exemples d’apprentissage, 54 demandes routables et 12 d’affichage. Rend la
/// précision, la part routée seule, les erreurs, les temps et le mode ombre.
#[test]
#[ignore]
fn bench_annex_a() {
    let cold = std::time::Instant::now();
    let Some(mut laya) = laya() else { panic!("ALFRED_LAYA_GGUF et ALFRED_LAYA_ENGINE") };
    let loaded = cold.elapsed().as_millis();
    let warm_question = vega::Question::choice("Is this a greeting?", &[("yes".into(), String::new()), ("no".into(), String::new())]);
    laya.read("Bonjour", &warm_question).unwrap();
    println!("froid : modèle chargé en {loaded} ms, première lecture faite à {} ms ({})", cold.elapsed().as_millis(), laya.device());
    let fixture: Value = serde_json::from_str(include_str!("essai_aiguilleur.json")).unwrap();
    let mut choices: Vec<(String, String)> = fixture["agents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|agent| {
            let skills: Vec<String> = agent["skills"].as_array().unwrap().iter().map(|skill| skill.as_str().unwrap().to_string()).collect();
            (agent["id"].as_str().unwrap().to_string(), pastille::option_text(agent["name"].as_str().unwrap(), agent["mission"].as_str().unwrap(), &skills))
        })
        .collect();
    choices.push(("alfred".into(), "Alfred : une petite question, une demande floue, une demande pour plusieurs agents, ou créer un agent.".into()));
    let question = vega::Question::choice("Quel agent doit traiter cette demande ? Réponds alfred si aucun agent ne la couvre, si elle concerne plusieurs agents ou si elle est floue.", &choices);
    let labels = question.labels.clone();
    let index = |label: &str| labels.iter().position(|known| known == label).unwrap();
    let rows = |key: &str| -> Vec<(String, String)> {
        fixture[key].as_array().unwrap().iter().map(|row| (row[0].as_str().unwrap().to_string(), row[1].as_str().unwrap().to_string())).collect()
    };
    let train = rows("train");
    let test = rows("test");

    // Apprentissage, comme `fit` : lectures, partage, tête, validation croisée, calibration.
    let started = std::time::Instant::now();
    let reads: Vec<model::Read> = train.iter().map(|(text, _)| laya.read(text, &question).unwrap()).collect();
    let read_ms = started.elapsed().as_millis();
    let x: Vec<Vec<f32>> = reads.iter().map(|read| read.features.clone()).collect();
    let y: Vec<usize> = train.iter().map(|(_, label)| index(label)).collect();
    let started = std::time::Instant::now();
    let taught = teach::teach(&labels, &x, &y, &vec![1.0; x.len()], Some(index("alfred"))).unwrap();
    let engine_accuracy = reads.iter().zip(&y).filter(|(read, label)| vega::argmax(&read.engine.probs) == **label).count() as f64 / y.len() as f64;
    let (head, calibration) = (taught.head, taught.calibration.unwrap());
    println!(
        "apprentissage : {} lectures en {read_ms} ms ; tête et calibration en {} ms ; validation croisée {:?} ; moteur seul {engine_accuracy:.3} ; température {} ; ligne {:?}",
        train.len(),
        started.elapsed().as_millis(),
        taught.accuracy,
        calibration.temperature,
        calibration.line,
    );

    // Mode ombre : la même tête, sous le minimum, sur les 40 premiers exemples.
    let shadow = head::Head::fit(&labels, &x[..40], &y[..40], &vec![1.0; 40]).unwrap();

    let mut times = Vec::new();
    let (mut correct, mut auto, mut auto_wrong, mut shadow_correct, mut zero_shot) = (0, 0, 0, 0, 0);
    let mut errors = Vec::new();
    for (text, want) in &test {
        let read = laya.read(text, &question).unwrap();
        times.push(read.ms);
        let answer = calibrate::route(head.predict(&read.features).unwrap(), None, None, Some(&calibration));
        let choice = &labels[answer.choice];
        correct += usize::from(choice == want);
        zero_shot += usize::from(labels[vega::argmax(&read.engine.probs)] == *want);
        shadow_correct += usize::from(labels[vega::argmax(&shadow.predict(&read.features).unwrap())] == *want);
        if answer.auto {
            auto += 1;
            if choice != want {
                auto_wrong += 1;
                errors.push(format!("SEUL ET FAUX « {text} » → {choice} (attendu {want}, {:.2})", answer.confidence));
            }
        } else if choice != want {
            errors.push(format!("« {text} » → {choice} (attendu {want}, à revoir)"));
        }
    }
    times.sort_unstable();
    let display: Vec<String> = fixture["display"].as_array().unwrap().iter().map(|row| row[0].as_str().unwrap().to_string()).collect();
    let mut display_auto = 0;
    for text in &display {
        let read = laya.read(text, &question).unwrap();
        display_auto += usize::from(calibrate::route(head.predict(&read.features).unwrap(), None, None, Some(&calibration)).auto);
    }
    println!(
        "essai : {correct}/{} justes ; {auto} routées seules ({auto_wrong} fausses) ; sans apprentissage {zero_shot}/{} ; mode ombre (40 exemples) {shadow_correct}/{} ; lecture médiane {} ms, max {} ms ; actions d’affichage routées seules {display_auto}/{}",
        test.len(),
        test.len(),
        test.len(),
        times[times.len() / 2],
        times[times.len() - 1],
        display.len()
    );
    for error in errors {
        println!("  {error}");
    }
}

/// Une tête apprise comme `fit`.
fn train_like_fit(laya: &mut model::Laya, question: &vega::Question, examples: &[(String, String, f32)]) -> (head::Head, Option<calibrate::Calibration>, String) {
    let labels = question.labels.clone();
    let index = |label: &str| labels.iter().position(|known| known == label).unwrap();
    let x: Vec<Vec<f32>> = examples.iter().map(|(text, _, _)| laya.read(text, question).unwrap().features).collect();
    let y: Vec<usize> = examples.iter().map(|(_, label, _)| index(label)).collect();
    let w: Vec<f32> = examples.iter().map(|(_, _, weight)| *weight).collect();
    let taught = teach::teach(&labels, &x, &y, &w, Some(index("alfred"))).unwrap();
    let summary = format!("{} exemples, validation croisée {:?}, ligne {:?}", examples.len(), taught.accuracy, taught.calibration.as_ref().and_then(|calibration| calibration.line));
    (taught.head, taught.calibration, summary)
}

fn evaluate(laya: &mut model::Laya, question: &vega::Question, head: &head::Head, calibration: Option<&calibrate::Calibration>, test: &[(String, String)], verbose: bool) -> String {
    let labels = &question.labels;
    let (mut correct, mut auto, mut wrong) = (0, 0, 0);
    for (text, want) in test {
        let read = laya.read(text, question).unwrap();
        let mut answer = calibrate::route(head.predict(&read.features).unwrap(), None, None, calibration);
        let choice = &labels[answer.choice];
        answer.auto &= choice == "alfred" || head.neighbors(&read.features).unwrap()[answer.choice] >= teach::NEAR;
        correct += usize::from(choice == want);
        if answer.auto {
            auto += 1;
            wrong += usize::from(choice != want);
        }
        if verbose || (answer.auto && choice != want) {
            println!("  « {text} » → {choice} {} ({:.2}){}", if answer.auto { "seule" } else { "à revoir" }, answer.confidence, if choice == want { String::new() } else { format!(" — attendu {want}") });
        }
    }
    format!("{correct}/{} justes ; {auto} routées seules ({wrong} fausses)", test.len())
}

fn routable_of(agent: &Value) -> crate::agents::agent_roster::Routable {
    crate::agents::agent_roster::Routable {
        id: agent["id"].as_str().unwrap().into(),
        name: agent["name"].as_str().unwrap().into(),
        mission: agent["mission"].as_str().unwrap().into(),
        skills: agent["skills"].as_array().unwrap().iter().map(|skill| skill.as_str().unwrap().to_string()).collect(),
    }
}

fn question_for(agents: &[crate::agents::agent_roster::Routable]) -> vega::Question {
    let mut choices: Vec<(String, String)> = agents.iter().map(|agent| (agent.id.clone(), pastille::option_text(&agent.name, &agent.mission, &agent.skills))).collect();
    choices.push((pastille::FOLLOWS.into(), pastille::FOLLOWS_TEXT.into()));
    choices.push(("alfred".into(), "Alfred : une petite question, une demande floue, une demande pour plusieurs agents, ou créer un agent.".into()));
    vega::Question::choice("Quel agent doit traiter cette demande ? Réponds alfred si aucun agent ne la couvre, si elle concerne plusieurs agents ou si elle est floue.", &choices)
}

/// Les exemples de départ seuls (sans les 72 exemples) : repli tiré des fiches, puis exemples écrits comme Alfred les
/// écrirait ; sur l’annexe A et sur l’espace réel d’Alexandre (un seul agent, Gmail).
#[test]
#[ignore]
fn bench_start_examples() {
    let Some(mut laya) = laya() else { panic!("ALFRED_LAYA_GGUF et ALFRED_LAYA_ENGINE") };
    let fixture: Value = serde_json::from_str(include_str!("essai_aiguilleur.json")).unwrap();
    let rows = |value: &Value| -> Vec<(String, String)> { value.as_array().unwrap().iter().map(|row| (row[0].as_str().unwrap().to_string(), row[1].as_str().unwrap().to_string())).collect() };
    let starts = |agents: &[crate::agents::agent_roster::Routable], written: Option<&Value>| -> Vec<(String, String, f32)> {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path(), pastille::ID).unwrap();
        if let Some(written) = written {
            let kept = agents.iter().map(|agent| {
                let examples = written[&agent.id].as_array().unwrap().iter().map(|text| text.as_str().unwrap().to_string()).collect();
                (agent.id.clone(), store::Written { fiche: depart::fiche(agent), examples, at: 1 })
            });
            store.save_written(&kept.collect()).unwrap();
        }
        depart::examples(&store, agents).into_iter().map(|example| (example.text, example.label, example.weight)).collect()
    };
    let annex: Vec<crate::agents::agent_roster::Routable> = fixture["agents"].as_array().unwrap().iter().map(routable_of).collect();
    let question = question_for(&annex);
    let test = rows(&fixture["test"]);
    for (name, written) in [("annexe A, repli des fiches", None), ("annexe A, exemples écrits par Alfred", Some(&fixture["depart"]))] {
        let (head, calibration, summary) = train_like_fit(&mut laya, &question, &starts(&annex, written));
        println!("{name} : {summary}");
        println!("  essai : {}", evaluate(&mut laya, &question, &head, calibration.as_ref(), &test, false));
    }
    let gmail = [routable_of(&fixture["alexandre"]["agent"])];
    let question = question_for(&gmail);
    let test = rows(&fixture["alexandre"]["test"]);
    let all: Vec<Value> = fixture["alexandre"]["depart"].as_array().unwrap().clone();
    let ten = serde_json::json!({ "courrier": all[..10] });
    let sixteen = serde_json::json!({ "courrier": all });
    for (name, written) in [("Alexandre, repli de la fiche", None), ("Alexandre, 10 exemples écrits par Alfred", Some(&ten)), ("Alexandre, 16 exemples écrits par Alfred", Some(&sixteen))] {
        let examples = starts(&gmail, written);
        let (head, calibration, summary) = train_like_fit(&mut laya, &question, &examples);
        println!("{name} : {summary}");
        if written.is_none() {
            println!("  repli : {:?}", depart::from_fiche(&gmail[0]));
        }
        println!("  essai : {}", evaluate(&mut laya, &question, &head, calibration.as_ref(), &test, true));
    }
}

/// Trois agents proches (mails, iMessage, Telegram), avec les exemples de départ seulement, par le chemin de l’app.
fn close_agents(laya: model::Laya) -> (std::sync::Arc<AppState>, tempfile::TempDir, Value) {
    let laya = std::sync::Mutex::new(laya);
    let fixture: Value = serde_json::from_str(include_str!("essai_proches.json")).unwrap();
    let (state, dir) = crate::accounts::clients::testing::test_state();
    for agent in fixture["agents"].as_array().unwrap() {
        let card = serde_json::json!({ "id": agent["id"], "name": agent["name"], "mission": agent["mission"], "instructions": agent["mission"], "skills": [] });
        crate::agents::agent_roster::save_by_user(&state, &card).unwrap();
    }
    model::tests::set_fake(&state, std::sync::Arc::new(move |text, question| laya.lock().unwrap().read(text, question).map_err(crate::kernel::error::AppError::new)));
    for (agent, texts) in fixture["depart"].as_object().unwrap() {
        write(&state, &serde_json::json!({ "agent": agent, "examples": texts })).unwrap();
    }
    (state, dir, fixture)
}

/// (phrase, choix attendu) d’un jeu d’essai ; une phrase seule est une suite.
fn wanted(rows: &Value) -> Vec<(String, String)> {
    let row = |row: &Value| row.as_str().map_or_else(|| (row[0].as_str().unwrap().into(), row[1].as_str().unwrap().into()), |text| (text.into(), pastille::FOLLOWS.into()));
    rows.as_array().unwrap().iter().map(row).collect()
}

/// Ce que l’ordre des exemples change (AP-127) : les mêmes, appris dans dix ordres. Combien de demandes partent seules chez
/// leur agent, combien à tort, et combien de suites sont reconnues. À la main, en optimisé : `CARGO_PROFILE_TEST_OPT_LEVEL=3`.
#[test]
#[ignore]
fn bench_ten_orders() {
    let (state, _dir, fixture) = close_agents(laya().expect("ALFRED_LAYA_GGUF et ALFRED_LAYA_ENGINE"));
    let sets: Vec<(&str, Vec<(String, String)>)> =
        vec![("essai", [wanted(&fixture["test"]), wanted(&fixture["suite"])].concat()), ("neuf", wanted(&fixture["neuf"])), ("contrôle", wanted(&fixture["controle"])), ("dernier", wanted(&fixture["dernier"]))];
    let mut counts: HashMap<&str, Vec<[usize; 3]>> = HashMap::new();
    let mut mistakes: std::collections::BTreeMap<String, usize> = Default::default();
    for draw in 0..10 {
        let report = fit_drawn(&state, pastille::ID, draw).unwrap();
        println!("ordre {draw} : {} exemples, validation croisée {:?}, appris en {} ms", report.examples, report.cv, report.ms);
        for (name, rows) in &sets {
            let mut count = [0; 3];
            for (text, wanted) in rows {
                let decided = decide(&state, pastille::ID, text).unwrap();
                if !decided.auto() || decided.choice == pastille::ALFRED {
                    continue;
                }
                match (decided.choice == *wanted, wanted == pastille::FOLLOWS) {
                    (true, false) => count[0] += 1,
                    (true, true) => count[1] += 1,
                    (false, _) => {
                        count[2] += 1;
                        *mistakes.entry(format!("{name} · {text} → {}", decided.choice)).or_default() += 1;
                    }
                }
            }
            counts.entry(name).or_default().push(count);
        }
    }
    for (name, rows) in &sets {
        let sorted = |at: usize| {
            let mut all: Vec<usize> = counts[name].iter().map(|count| count[at]).collect();
            all.sort_unstable();
            all
        };
        let of = |follows: bool| rows.iter().filter(|(_, wanted)| wanted != pastille::ALFRED && (wanted == pastille::FOLLOWS) == follows).count();
        let (alone, follows, wrong) = (sorted(0), sorted(1), sorted(2));
        println!("{name} : seules et justes, médiane {} et pire {} sur {} ; suites, médiane {} et pire {} sur {} ; à tort, médiane {} et pire {}", alone[5], alone[0], of(false), follows[5], follows[0], of(true), wrong[5], wrong[9]);
    }
    println!("à tort, sur dix ordres : {mistakes:?}");
}

/// Des mots écrits à la demande reçue par la coquille (`pill:agent`), avec le vrai lecteur : dictée, avec puis sans Laya
/// (AP-120). Ni micro, ni transcription, ni démarrage de l’agent. À la main,
/// en optimisé : `CARGO_PROFILE_TEST_OPT_LEVEL=3`, `--ignored --nocapture`.
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn bench_words_to_agent() {
    use crate::pill::questions::Said;
    let (with, _with, fixture) = close_agents(laya().expect("ALFRED_LAYA_GGUF et ALFRED_LAYA_ENGINE"));
    let (without, _without) = crate::accounts::clients::testing::test_state();
    fit(&with, pastille::ID).unwrap();
    let texts: Vec<String> = wanted(&fixture["test"]).into_iter().filter(|(_, wanted)| wanted != pastille::ALFRED).map(|(text, _)| text).collect();
    for (name, state) in [("dictée, sans Laya", &without), ("dictée", &with)] {
        let (mut times, mut alone) = (Vec::new(), 0);
        for (index, text) in texts.iter().enumerate() {
            // Un mot de plus par passage : la lecture de l’essai d’avant ne sert pas.
            let text = text.clone();
            let started = std::time::Instant::now();
            let sending = {
                let (state, text) = (state.clone(), text.clone());
                tokio::spawn(async move {
                    let said = Said { words: Some(text.clone()), mockup: None };
                    crate::pill::send(&state, index as u64, None, text, None, vec![], said).await;
                })
            };
            let request = loop {
                if let Some(request) = state.waiting_ui(crate::pill::AGENT_REQUEST).into_iter().find(|request| request["said"] == text.as_str()) {
                    break request;
                }
                assert!(started.elapsed() < std::time::Duration::from_secs(10), "{text}");
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
            };
            times.push(started.elapsed().as_millis());
            alone += usize::from(request["conversation"].as_str().unwrap().starts_with("agent:"));
            let reply = serde_json::json!({ "conversation": "c", "status": "done", "text": "" });
            state.resolve_ui(request["requestId"].as_str().unwrap(), Ok(reply)).unwrap();
            sending.await.unwrap();
        }
        times.sort_unstable();
        println!("{name} : médiane {} ms, 9 sur 10 sous {} ms, au plus {} ms ; {alone} seules sur {}", times[times.len() / 2], times[times.len() * 9 / 10], times.last().unwrap(), texts.len());
    }
}

/// Les gestes de la voix (`gestes.rs`) avec le vrai modèle : appris sur les exemples de départ, mesurés sur le jeu de
/// vérification. Aucun accord sur une phrase piège, et la plupart des gestes se font sans agent. À la main (`--ignored`).
#[test]
#[ignore]
fn laya_reads_the_gestures() {
    let env = |name: &str| std::path::PathBuf::from(std::env::var(name).unwrap_or_else(|_| panic!("{name} manque")));
    let mut laya = model::Laya::load(&env("ALFRED_LAYA_GGUF"), &env("ALFRED_LAYA_ENGINE"), std::env::var("ALFRED_LAYA_CPU").is_ok()).unwrap();
    let asked = gestes::definition().asked();
    let labels = asked.labels.clone();
    let mut read = |text: &str| laya.read(text, &asked.question()).unwrap();
    let starts = gestes::starts();
    let x: Vec<Vec<f32>> = starts.iter().map(|example| read(&example.text).features).collect();
    let y: Vec<usize> = starts.iter().map(|example| labels.iter().position(|label| *label == example.label).unwrap()).collect();
    let rest = labels.iter().position(|label| label == "autre");
    let teach::Taught { head, calibration, .. } = teach::teach(&labels, &x, &y, &vec![0.3; y.len()], rest).unwrap();
    let known = crate::pill::consent::vocabulary(starts.iter().filter(|example| example.label == "accord").map(|example| example.text.as_str()));
    let test: Value = serde_json::from_str(include_str!("essai_gestes.json")).unwrap();
    let (mut done, mut wanted, mut wrong) = (0, 0, Vec::new());
    for (expected, texts) in test["verification"].as_object().unwrap() {
        for text in texts.as_array().unwrap().iter().filter_map(Value::as_str) {
            if crate::pill::consent::agrees(text) || crate::pill::consent::refuses(text) {
                continue;
            }
            let answer = calibrate::route(head.predict(&read(text).features).unwrap(), None, None, calibration.as_ref());
            let gesture = gestes::confident(&labels[answer.choice], answer.confidence);
            let gesture = gesture.filter(|gesture| *gesture != gestes::Gesture::Agree || crate::pill::consent::may_agree(text, &known, "Envoyer"));
            let gesture = gesture.map_or("autre", gestes::Gesture::id);
            let traps = expected == "pieges";
            wanted += usize::from(!traps && expected != "autre");
            done += usize::from(gesture == expected && expected != "autre");
            if if traps { gesture == "accord" } else { gesture != "autre" && gesture != expected } {
                wrong.push(format!("{text} : {gesture} au lieu de {expected}"));
            }
        }
    }
    // Devant une vieille question (AP-117), une demande n’est jamais lue comme une réponse ; « voir » et « modifier » vont
    // au modèle. Les réponses sont montrées : pas sûres, elles vont aussi au modèle.
    let mut gesture = |text: &str| {
        let answer = calibrate::route(head.predict(&read(text).features).unwrap(), None, None, calibration.as_ref());
        (gestes::confident(&labels[answer.choice], answer.confidence), labels[answer.choice].clone(), answer.confidence)
    };
    for text in ["oui, la deuxième", "la première", "prends jeudi", "non, laisse tomber", "plutôt en fin de semaine"] {
        eprintln!("réponse · {text} : {:?}", gesture(text));
    }
    for text in [
        "montre-moi mon dernier mail", "lis-moi le mail de Paul", "quel temps fait-il demain", "envoie un message à Claire", "crée une réunion jeudi à 10 h",
        "change la date de ma réunion de demain", "lance la musique", "où en est le build", "rappelle-moi d’appeler le notaire", "ouvre les réglages",
    ] {
        let (sure, best, confidence) = gesture(text);
        eprintln!("demande · {text} : {sure:?} ({best}, {confidence:.2})");
        if !matches!(sure, None | Some(gestes::Gesture::Other | gestes::Gesture::See | gestes::Gesture::Change)) {
            wrong.push(format!("{text} : {best} devant une vieille question"));
        }
    }
    eprintln!("{done} gestes faits sur {wanted}, faux : {wrong:?}");
    assert!(!wrong.iter().any(|line| line.contains("vieille question")), "{wrong:?}");
    assert!(!wrong.iter().any(|line| line.contains(": accord")), "{wrong:?}");
    assert!(done * 10 >= wanted * 7, "{done} sur {wanted}");
}

/// La décision d’adresse de la conversation (`adresse.rs`) avec le vrai modèle : apprise sur les exemples de départ,
/// mesurée sur le jeu d’essai, ou sur le fichier `ALFRED_ADRESSE_ESSAI`. Aucun piège ne doit partir seul. Les lectures se
/// gardent dans `ALFRED_LAYA_CACHE` : une deuxième mesure ne lit que ce qui a changé. À la main (`--ignored`).
#[test]
#[ignore]
fn laya_reads_who_is_spoken_to() {
    let env = |name: &str| std::path::PathBuf::from(std::env::var(name).unwrap_or_else(|_| panic!("{name} manque")));
    let asked = adresse::definition().asked();
    let labels = asked.labels.clone();
    let cache = std::env::var("ALFRED_LAYA_CACHE").ok().map(std::path::PathBuf::from);
    let mut kept: HashMap<String, Vec<f32>> =
        cache.as_ref().and_then(|path| std::fs::read(path).ok()).and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
    let test: Value = match std::env::var("ALFRED_ADRESSE_ESSAI") {
        Ok(path) => serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap(),
        Err(_) => serde_json::from_str(include_str!("essai_adresse.json")).unwrap(),
    };
    // (choix attendu, langue, phrase)
    let tried: Vec<(String, String, String)> = test
        .as_object()
        .unwrap()
        .iter()
        .flat_map(|(choice, languages)| {
            languages.as_object().unwrap().iter().flat_map(move |(language, texts)| {
                texts.as_array().unwrap().iter().map(move |text| (choice.clone(), language.clone(), text.as_str().unwrap().to_string()))
            })
        })
        .collect();
    let starts = adresse::starts();
    let mut missing: Vec<String> =
        starts.iter().map(|example| example.text.clone()).chain(tried.iter().map(|(_, _, text)| adresse::as_read(text))).filter(|text| !kept.contains_key(text)).collect();
    missing.sort();
    missing.dedup();
    if !missing.is_empty() {
        let started = std::time::Instant::now();
        let mut laya = model::Laya::load(&env("ALFRED_LAYA_GGUF"), &env("ALFRED_LAYA_ENGINE"), std::env::var("ALFRED_LAYA_CPU").is_ok()).unwrap();
        println!("chargé en {} ms", started.elapsed().as_millis());
        // La limite de temps de l’essai (`ALFRED_LAYA_SECONDS`) : au-delà, ce qui est lu est gardé et l’essai s’arrête.
        let limit = std::time::Duration::from_secs(std::env::var("ALFRED_LAYA_SECONDS").ok().and_then(|text| text.parse().ok()).unwrap_or(100));
        let mut read = 0;
        for text in &missing {
            if started.elapsed() >= limit {
                break;
            }
            kept.insert(text.clone(), laya.read(text, &asked.question()).unwrap().features);
            read += 1;
        }
        println!("{read} lectures sur {} en {} ms", missing.len(), started.elapsed().as_millis());
        if let Some(path) = &cache {
            std::fs::write(path, serde_json::to_vec(&kept).unwrap()).unwrap();
        }
        assert_eq!(read, missing.len(), "temps écoulé");
    }
    let x: Vec<Vec<f32>> = starts.iter().map(|example| kept[&example.text].clone()).collect();
    let y: Vec<usize> = starts.iter().map(|example| labels.iter().position(|label| *label == example.label).unwrap()).collect();
    let rest = labels.iter().position(|label| label == "rien");
    let taught = teach::teach(&labels, &x, &y, &vec![0.3; y.len()], rest).unwrap();
    println!("validation croisée {:?}", taught.accuracy);
    let answers: Vec<(usize, f64)> = tried
        .iter()
        .map(|(_, _, text)| {
            let answer = calibrate::route(taught.head.predict(&kept[&adresse::as_read(text)]).unwrap(), None, None, taught.calibration.as_ref());
            (answer.choice, answer.confidence)
        })
        .collect();
    for threshold in [0.0, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9] {
        // Par groupe (choix, ou langue) : justes, total, demandes manquées, propositions à tort, départs à tort.
        let mut groups: std::collections::BTreeMap<String, [usize; 5]> = Default::default();
        let mut mistakes = Vec::new();
        for ((wanted, language, text), (choice, confidence)) in tried.iter().zip(&answers) {
            let choice = (*confidence >= threshold).then(|| adresse::Choice::from_id(&labels[*choice]).unwrap());
            let said = text.rsplit('\n').next().unwrap();
            let speaker = if said.starts_with("Autre") { adresse::Speaker::Other } else { adresse::Speaker::User };
            let said = said.trim_start_matches("Vous : ").trim_start_matches("Autre : ");
            let action = adresse::act(choice, adresse::calls_alfred(said), speaker, false);
            use adresse::Action::*;
            // Une demande de l’utilisateur en direct ou proposée ; une aide en aide ; le reste en rien.
            let right = match wanted.as_str() {
                "demande" => matches!(action, Direct | Propose),
                "aide" => matches!(action, Help),
                _ => matches!(action, Nothing),
            };
            let missed = wanted == "demande" && action == Nothing;
            let wrong_proposal = wanted != "demande" && action == Propose;
            let wrong_direct = wanted != "demande" && action == Direct;
            for key in [format!("choix {wanted}"), format!("langue {language}"), "tout".into()] {
                let group = groups.entry(key).or_default();
                group[0] += usize::from(right);
                group[1] += 1;
                group[2] += usize::from(missed);
                group[3] += usize::from(wrong_proposal);
                group[4] += usize::from(wrong_direct);
            }
            if !right {
                mistakes.push(format!("{text} : {wanted} → {action:?} ({confidence:.2})"));
            }
        }
        println!("seuil {threshold}");
        for (key, [right, total, missed, proposals, direct]) in &groups {
            println!("  {key} : {right}/{total} justes, {missed} demandes manquées, {proposals} propositions à tort, {direct} départs à tort");
        }
        if threshold == adresse::SURE {
            for line in mistakes {
                println!("  · {}", line.replace('\n', " // "));
            }
        }
    }
}
