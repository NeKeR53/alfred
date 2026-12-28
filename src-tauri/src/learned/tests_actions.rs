//! La couche de décision (AP-174) : sa table, ses phrases, et sa mesure avec le vrai modèle (à la main).

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use serde_json::Value;

use super::*;
use crate::learned::{calibrate, model, teach};

const LANGUAGES: [&str; 5] = ["fr", "en", "de", "es", "it"];

/// Le corpus des ordres et des pièges : jamais vu à l’apprentissage. (langue, ordre attendu ou `None`, phrase, de côté)
fn corpus() -> Vec<(String, Option<String>, String, bool)> {
    let corpus: Value = serde_json::from_str(include_str!("../pill/orders_corpus.json")).unwrap();
    let mut phrases = Vec::new();
    let mut add = |lang: &str, order: Option<&str>, list: &Value| {
        for (at, said) in list.as_array().unwrap().iter().filter_map(Value::as_str).enumerate() {
            phrases.push((lang.to_string(), order.map(str::to_string), said.to_string(), at % 4 == 3));
        }
    };
    for (lang, orders) in corpus["orders"].as_object().unwrap() {
        for (order, list) in orders.as_object().unwrap() {
            add(lang, Some(order), list);
        }
    }
    for (lang, list) in corpus["traps"].as_object().unwrap() {
        add(lang, None, list);
    }
    phrases
}

/// L’action de la table et la situation d’un ordre du corpus.
fn expected(order: &str) -> (&'static str, &'static str) {
    match order {
        "next" | "previous" => (if order == "next" { "next" } else { "previous" }, TELLING),
        "first" | "last" | "page" | "show" => ("play", TELLING),
        "pause" => ("pause", TELLING),
        "stop" => ("pause", TELLING),
        "resume" => ("resume", PAUSED),
        "replay" => ("replay", PAUSED),
        "restart" => ("restart", PAUSED),
        "retell" => ("voice", PAUSED),
        "start" => ("start", WAITING),
        "open" => ("open", WAITING),
        "reopen" => ("reopen", NOTHING),
        "close" => ("close", VIEW),
        "stop_tale" => ("close", TELLING),
        "close_all" => ("close_all", VIEW),
        "show_stack" => ("stack", NOTHING),
        "hush" => ("hush", TELLING),
        "listen_start" => ("listen_start", NOTHING),
        "listen_stop" => ("listen_stop", LISTENING),
        "show_meeting" => ("meeting_show", LISTENING),
        "start_conversation" => ("live_start", NOTHING),
        "stop_conversation" => ("live_stop", LIVE),
        "open_app" => ("open_app", NOTHING),
        _ => (AGENT, NOTHING),
    }
}

#[test]
fn each_action_has_its_phrases_in_five_languages_and_never_the_corpus() {
    let normal = crate::learned::store::normal;
    for (id, ..) in ACTIONS {
        let languages = written().get(*id).unwrap_or_else(|| panic!("{id} sans phrases"));
        for lang in LANGUAGES {
            let count = languages.get(lang).map_or(0, Vec::len);
            let least = if *id == AGENT { 15 } else if lang == "fr" { 60 } else { 15 };
            assert!(count >= least, "{id} {lang} : {count}");
        }
    }
    let seen: HashSet<String> = corpus().iter().map(|(_, _, said, _)| normal(said)).collect();
    let copied: Vec<&String> = written().values().flat_map(|languages| languages.values().flatten()).filter(|said| seen.contains(&normal(said))).collect();
    assert!(copied.is_empty(), "{copied:?}");
    // Chaque action a son ordre, avec un numéro quand il en faut un.
    for (id, ..) in ACTIONS.iter().filter(|(id, ..)| *id != AGENT) {
        assert!(crate::pill::orders::of_action(id, "joue la slide 4", &[]).is_some(), "{id}");
    }
    assert!(crate::pill::orders::of_action("play", "joue la slide", &[]).is_none());
}

/// La tête livrée correspond aux phrases de départ d’aujourd’hui : sinon, la refaire (`laya_learns_the_actions`).
#[test]
fn the_shipped_head_is_made_of_the_start_phrases() {
    let shipped = shipped().expect("tête livrée illisible");
    assert_eq!(shipped.asked, definition().asked());
    assert_eq!(shipped.report.start_key, crate::learned::start_key(&starts()), "phrases changées : refaire la tête");
    assert!(shipped.report.served && shipped.head.is_some());
}

/// Apprend la tête livrée avec le vrai modèle, l’écrit, et mesure sur le corpus, jamais vu. À la main :
/// `ALFRED_LAYA_GGUF=… ALFRED_LAYA_ENGINE=… ALFRED_LAYA_CACHE=… cargo test --lib laya_learns_the_actions -- --ignored --nocapture`
#[test]
#[ignore]
fn laya_learns_the_actions() {
    let env = |name: &str| std::path::PathBuf::from(std::env::var(name).unwrap_or_else(|_| panic!("{name} manque")));
    let mut laya = model::Laya::load(&env("ALFRED_LAYA_GGUF"), &env("ALFRED_LAYA_ENGINE"), std::env::var("ALFRED_LAYA_CPU").is_ok()).unwrap();
    let asked = definition().asked();
    let labels = asked.labels.clone();
    let mut read = |text: &str| laya.read(text, &asked.question()).unwrap();
    let starts = starts();
    let began = Instant::now();
    let x: Vec<Vec<f32>> = starts.iter().map(|example| read(&example.text).features).collect();
    let read_in = began.elapsed();
    let y: Vec<usize> = starts.iter().map(|example| labels.iter().position(|label| *label == example.label).unwrap()).collect();
    let weights: Vec<f32> = starts.iter().map(|example| example.weight).collect();
    let rest = labels.iter().position(|label| label == AGENT);
    let began = Instant::now();
    let teach::Taught { head, calibration, accuracy, judged } = teach::teach(&labels, &x, &y, &weights, rest).unwrap();
    println!("{} exemples lus en {:.0} s, tête apprise en {:.1} s, validation croisée {accuracy:?}", starts.len(), read_in.as_secs_f32(), began.elapsed().as_secs_f32());
    let report = crate::learned::store::Report {
        examples: starts.len(),
        start: starts.len(),
        start_key: crate::learned::start_key(&starts),
        fit_rows: starts.len(),
        calibration_rows: judged,
        cv: accuracy,
        served: true,
        ..Default::default()
    };
    let trained = Trained { asked: asked.clone(), head: Some(head), calibration, report };
    let out = tempfile::tempdir().unwrap();
    crate::learned::store::Store::open(out.path(), ID).unwrap().save_trained(&trained).unwrap();
    let written = walk(out.path()).into_iter().find(|file| file.ends_with("tete.json")).unwrap();
    std::fs::copy(written, concat!(env!("CARGO_MANIFEST_DIR"), "/src/learned/actions_tete.json")).unwrap();

    // La mesure : chaque phrase du corpus dans la situation où elle se dit ; un piège dans toutes.
    let head = trained.head.as_ref().unwrap();
    let mut outcomes = Vec::new();
    let mut times = Vec::new();
    for (lang, order, said, held) in corpus() {
        let situations: Vec<&str> = match &order {
            Some(order) => vec![expected(order).1],
            None => vec![NOTHING, TELLING, PAUSED, LISTENING],
        };
        let want = order.as_deref().map_or(AGENT, |order| expected(order).0);
        let by_rules = crate::pill::orders::read(&said, &[]).is_some();
        for situation in situations {
            let began = Instant::now();
            let features = read(&read_text(&said, situation)).features;
            let answer = calibrate::route(head.predict(&features).unwrap(), None, None, trained.calibration.as_ref());
            times.push(began.elapsed().as_secs_f64() * 1000.0);
            outcomes.push((lang.clone(), want, said.clone(), held, by_rules, labels[answer.choice].clone(), answer.confidence));
        }
    }
    times.sort_by(f64::total_cmp);
    println!("lecture et tête : médiane {:.0} ms, p95 {:.0} ms", times[times.len() / 2], times[times.len() * 95 / 100]);
    // Seuils essayés sur les trois quarts ; les chiffres finaux sur le quart de côté.
    for raise in [0.0, 0.1, 0.2, 0.3, 0.35, 0.39] {
        for held in [false, true] {
            let mut count: HashMap<&str, [usize; 6]> = HashMap::new();
            let mut traps = Vec::new();
            for (lang, want, said, side, by_rules, choice, confidence) in &outcomes {
                if *side != held {
                    continue;
                }
                let threshold = ACTIONS.iter().find(|(id, ..)| id == choice).map_or(1.0, |action| (action.3 + raise).min(0.995));
                let done = (choice != AGENT && *confidence >= threshold).then_some(choice.as_str());
                for key in ["tout", if lang == "fr" { "fr" } else { "autres" }] {
                    // [pièges, faux déclenchements, ordres, bons par Laya, confiés à tort, mauvaise action]
                    let line = count.entry(key).or_default();
                    if *want == AGENT {
                        line[0] += 1;
                        line[1] += usize::from(done.is_some() && !by_rules);
                    } else {
                        line[2] += 1;
                        line[3] += usize::from(done == Some(*want));
                        line[4] += usize::from(done.is_none() && !by_rules);
                        line[5] += usize::from(!by_rules && done.is_some_and(|done| done != *want));
                    }
                }
                if *want == AGENT && done.is_some() && !by_rules {
                    traps.push(format!("{said} → {choice} {confidence:.2}"));
                }
            }
            let name = if held { "côté" } else { "réglage" };
            for key in ["fr", "tout"] {
                let [traps_count, wrong, orders, good, missed, bad] = count[key];
                println!("seuil +{raise} {name} {key} : Laya seule {good}/{orders} ; faux {wrong}/{traps_count} ; (après règles) confiés {missed}, mauvaise action {bad}");
            }
            if raise == 0.3 && !held {
                println!("{}", traps.iter().take(25).cloned().collect::<Vec<_>>().join("\n"));
            }
        }
    }
    let together = |held: bool, raise: f64| {
        let done = outcomes.iter().filter(|o| o.3 == held && o.1 != AGENT && o.0 == "fr");
        let all = done.clone().count();
        let ok = done.filter(|o| o.4 || (o.5 == o.1 && o.6 >= ACTIONS.iter().find(|a| a.0 == o.5).map_or(1.0, |a| (a.3 + raise).min(0.995)))).count();
        format!("{ok}/{all}")
    };
    for raise in [0.0, 0.2, 0.3, 0.39] {
        println!("règles + Laya, français, seuil +{raise} : réglage {}, côté {}", together(false, raise), together(true, raise));
    }
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(dir).unwrap().flatten().flat_map(|entry| if entry.path().is_dir() { walk(&entry.path()) } else { vec![entry.path()] }).collect()
}
