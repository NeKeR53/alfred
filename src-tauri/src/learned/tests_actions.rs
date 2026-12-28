//! La couche de décision (AP-174) : sa table, ses phrases, et sa mesure avec le vrai modèle (à la main).

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use serde_json::Value;
use sha2::Digest;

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
    let desk: Value = serde_json::from_str(include_str!("../desk/pieges.json")).unwrap();
    for (at, trap) in desk.as_array().into_iter().flatten().enumerate() {
        let text = |key: &str| trap[key].as_str().unwrap_or_default().to_string();
        phrases.push((text("lang"), None, text("text"), trap["cote"] == true || at % 4 == 3));
    }
    // Jamais vu : une phrase qu’on apprend ne mesure rien.
    let normal = crate::learned::store::normal;
    let learned: HashSet<String> = starts().iter().map(|example| normal(example.text.lines().next().unwrap_or_default())).collect();
    phrases.retain(|(_, _, said, _)| !learned.contains(&normal(said)));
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

/// Au moins quarante façons françaises différentes par action, politesses ôtées : des mots collés devant ou derrière une
/// même phrase n’en font pas une autre.
/// Une correction se retient pour les mêmes mots, sur tout écran, sans réapprendre.
#[test]
fn locking_needs_the_computer_in_the_sentence() {
    for said in ["je pars, verrouille l'ordi", "Bloque l’écran, je sors", "lock my computer", "sperr den Bildschirm"] {
        assert!(names_computer(&read_text(said, TELLING)), "{said}");
    }
    // « écran » est aussi dans la situation : elle ne compte pas.
    for said in ["lock the spreadsheet column", "verrouille la cellule B4", "sperr die Spalte"] {
        assert!(!names_computer(&read_text(said, TELLING)), "{said}");
    }
}

#[test]
fn a_correction_is_kept_for_the_same_words() {
    let (state, _dir) = crate::clients::testing::test_state();
    assert_eq!(remembered(&state, &read_text("avance donc", TELLING)), None);
    crate::learned::learn(&state, ID, &read_text("avance donc", TELLING), "next", Source::Alfred).unwrap();
    crate::learned::learn(&state, ID, &read_text("Avance donc", PAUSED), AGENT, Source::Correction).unwrap();
    assert_eq!(remembered(&state, &read_text("avance donc", TELLING)).as_deref(), Some(AGENT));
}

#[test]
fn each_action_has_its_phrases_in_five_languages() {
    let bare = |said: &str| crate::pill::orders::bare(said);
    let mut short = Vec::new();
    let mut requests = 0;
    for (id, ..) in ACTIONS {
        let languages = written().get(*id).unwrap_or_else(|| panic!("{id} sans phrases"));
        for lang in LANGUAGES {
            let mut said: HashSet<String> = languages.get(lang).into_iter().flatten().map(|said| bare(said)).collect();
            said.extend(desk_phrases().iter().filter(|(action, language, _)| action == id && language == lang).map(|(.., said)| bare(said)));
            if said.len() < if lang == "fr" { 40 } else { 12 } {
                short.push(format!("{id} {lang} : {}", said.len()));
            }
        }
        if *id == AGENT {
            requests = languages.values().map(Vec::len).sum();
        }
    }
    assert!(short.is_empty(), "{short:?}");
    assert!(requests >= 400, "{requests} demandes pour l’agent");
    // Chaque action a son ordre, avec un numéro, un niveau ou une durée quand il en faut.
    for (id, ..) in ACTIONS.iter().filter(|(id, ..)| *id != AGENT) {
        let said = match *id {
            "play" => "joue la slide 4",
            "volume_set" | "brightness_set" => "mets 40",
            "timer" | "reminder" => "dans dix minutes",
            "app_open" => "ouvre Safari",
            id if id.starts_with("music_") => "la musique",
            _ => "vas-y",
        };
        assert!(crate::pill::orders::of_action(id, said, &[]).is_some(), "{id}");
    }
    assert!(crate::pill::orders::of_action("play", "joue la slide", &[]).is_none());
    assert!(crate::pill::orders::of_action("music_next", "la suivante", &[]).is_none());
    assert!(crate::pill::orders::of_action("app_open", "ouvre la page Badminton", &[]).is_none());
}

/// Ce qui est embarqué sert à tout le monde, et le dépôt est public : ni adresse, ni numéro long, ni lien, ni chemin, et
/// aucun nom propre hors des produits, lieux et jours listés ici.
#[test]
fn the_embedded_phrases_hold_nothing_personal() {
    const NAMES: &str = "Alfred Alfa Alpha Amazon Aperçu Atlas Bloc Bretagne Calculette Calendrier Chrome Discord Documents Excel Factures Figma Finder Firefox GitHub Go Jira Keynote Lisbonne Lyon Mac Mail Mails Musique Notas Note Notes Noël Outlook Pages Photos Photoshop Plans PowerPoint Pérou Réglages Rome Safari Saturday Slack Spanish Spotify Teams Terminal Terminale Thursday Tokyo WhatsApp Word YouTube Zoom Visual Studio Jardinage Gardening Giardinaggio Jardinería Badminton Montréal Pâques";
    let desk = include_str!("../desk/phrases.json");
    let written = written().values().flat_map(|languages| languages.iter().flat_map(|(language, list)| list.iter().map(move |said| (language.as_str(), said.as_str()))));
    let desk_said = desk_phrases().iter().map(|(_, language, said)| (language.as_str(), said.as_str()));
    let mut found = Vec::new();
    for (language, said) in written.chain(desk_said) {
        let digits = said.split(|c: char| !c.is_ascii_digit()).map(str::len).max().unwrap_or(0);
        if said.contains(['@', '/', '\\']) || said.contains("http") || digits > 4 {
            found.push(said.to_string());
        }
        // En allemand, tous les noms communs ont une majuscule.
        if language != "de" {
            let words = said.split(|c: char| !c.is_alphabetic()).filter(|word| word.chars().count() > 2).skip(1);
            found.extend(words.filter(|word| word.starts_with(char::is_uppercase) && word.chars().any(char::is_lowercase)).filter(|word| !NAMES.split(' ').any(|name| name == *word)).map(|word| format!("{word} : {said}")));
        }
    }
    assert!(!desk.is_empty() && found.is_empty(), "{found:?}");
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
    // Les lectures sont gardées (`ALFRED_LAYA_CACHE`, un fichier par phrase) : un nouvel essai ne les refait pas.
    let cache = std::env::var("ALFRED_LAYA_CACHE").ok().map(std::path::PathBuf::from);
    let x: Vec<Vec<f32>> = starts
        .iter()
        .enumerate()
        .map(|(at, example)| {
            if at % 500 == 0 {
                eprintln!("{at}/{} lus en {:.0} s", starts.len(), began.elapsed().as_secs_f32());
            }
            cached(cache.as_deref(), &example.text, &mut read)
        })
        .collect();
    let read_in = began.elapsed();
    eprintln!("{} traits par phrase ; lectures finies, apprentissage", x.first().map_or(0, Vec::len));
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
            let text = read_text(&said, situation);
            let features = cached(cache.as_deref(), &text, &mut read);
            let answer = calibrate::route(head.predict(&features).unwrap(), None, None, trained.calibration.as_ref());
            times.push(began.elapsed().as_secs_f64() * 1000.0);
            // Une action impossible sur cet écran : l’agent lit.
            let choice = if possible(&labels[answer.choice], situation) { labels[answer.choice].clone() } else { AGENT.to_string() };
            outcomes.push((lang.clone(), want, said.clone(), held, by_rules, choice, answer.confidence));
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
                let threshold = ACTIONS.iter().find(|(id, ..)| id == choice).map_or(1.0, |action| (action.2 + raise).min(0.995));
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
            if raise == 0.0 {
                traps.sort();
                traps.dedup();
                println!("{}", traps.join("\n"));
            }
        }
    }
    let together = |held: bool, raise: f64| {
        let done = outcomes.iter().filter(|o| o.3 == held && o.1 != AGENT && o.0 == "fr");
        let all = done.clone().count();
        let ok = done.filter(|o| o.4 || (o.5 == o.1 && o.6 >= ACTIONS.iter().find(|a| a.0 == o.5).map_or(1.0, |a| (a.2 + raise).min(0.995)))).count();
        format!("{ok}/{all}")
    };
    for raise in [0.0, 0.2, 0.3, 0.39] {
        println!("règles + Laya, français, seuil +{raise} : réglage {}, côté {}", together(false, raise), together(true, raise));
    }
}

/// Un examen écrit à part, jamais vu : une ligne JSON par cas, `{"said", "situation", "expect"}`. `situation` : `rien`,
/// `prête`, `en cours`, `en pause`, `finie`, `contenu`, `écoute`, `discussion`, ou la forme entière entre crochets.
/// `expect` : une action de [`ACTIONS`] ou `agent`. À la main :
/// `ACTIONS_EXAM=… ALFRED_LAYA_GGUF=… ALFRED_LAYA_ENGINE=… cargo test --lib laya_passes_the_exam -- --ignored --nocapture`
#[test]
#[ignore]
fn laya_passes_the_exam() {
    let env = |name: &str| std::path::PathBuf::from(std::env::var(name).unwrap_or_else(|_| panic!("{name} manque")));
    let exam = std::fs::read_to_string(env("ACTIONS_EXAM")).unwrap();
    let mut laya = model::Laya::load(&env("ALFRED_LAYA_GGUF"), &env("ALFRED_LAYA_ENGINE"), std::env::var("ALFRED_LAYA_CPU").is_ok()).unwrap();
    let trained = shipped().unwrap();
    let head = trained.head.as_ref().unwrap();
    let question = trained.asked.question();
    let labels = trained.asked.labels.clone();
    let (mut times, mut wrong) = (Vec::new(), Vec::new());
    // [ordres, bons, confiés à l’agent, mauvaise action, demandes, faux déclenchements]
    let mut totals = [[0usize; 6]; 2];
    for line in exam.lines().filter(|line| !line.trim().is_empty()) {
        let case: Value = serde_json::from_str(line).unwrap_or_else(|error| panic!("{line} : {error}"));
        let [said, named, want] = ["said", "situation", "expect"].map(|key| case[key].as_str().unwrap_or_else(|| panic!("{key} : {line}")));
        assert!(labels.iter().any(|label| label == want), "action inconnue : {want}");
        let situation = match named {
            "rien" => NOTHING,
            "prête" => WAITING,
            "en cours" => TELLING,
            "en pause" => PAUSED,
            "finie" => DONE,
            "contenu" => VIEW,
            "écoute" => LISTENING,
            "discussion" => LIVE,
            full => full,
        };
        let began = Instant::now();
        let features = laya.read(&read_text(said, situation), &question).unwrap().features;
        let answer = calibrate::route(head.predict(&features).unwrap(), None, None, trained.calibration.as_ref());
        times.push(began.elapsed().as_secs_f64() * 1000.0);
        let alone = confident(&labels[answer.choice], answer.confidence).filter(|action| possible(action, situation));
        let ruled = crate::pill::orders::read(said, &[]).map(|read| read.order);
        for (path, total) in totals.iter_mut().enumerate() {
            // Règles puis Laya : la règle décide quand elle lit la phrase.
            let (done, right) = match ruled.as_ref().filter(|_| path == 1) {
                Some(order) => (true, crate::pill::orders::of_action(want, said, &[]).is_some_and(|wanted| wanted == *order)),
                None => (alone.is_some(), alone == Some(want)),
            };
            if want == AGENT {
                total[4] += 1;
                total[5] += usize::from(done);
            } else {
                total[0] += 1;
                total[1] += usize::from(done && right);
                total[2] += usize::from(!done);
                total[3] += usize::from(done && !right);
            }
            let failed = if want == AGENT { done } else { !(done && right) };
            if path == 1 && failed {
                let how = ruled.as_ref().map_or_else(|| format!("{} {:.2}", labels[answer.choice], answer.confidence), |order| format!("règle {order:?}"));
                wrong.push(format!("« {said} » [{named}] attendu {want} : {how}"));
            }
        }
    }
    times.sort_by(f64::total_cmp);
    for (name, total) in ["Laya seule", "règles + Laya"].iter().zip(totals) {
        let [orders, good, missed, bad, requests, triggered] = total;
        println!("{name} : ordres bons {good}/{orders}, confiés {missed}, mauvaise action {bad} ; faux déclenchements {triggered}/{requests}");
    }
    if !times.is_empty() {
        println!("lecture et tête : médiane {:.0} ms, p95 {:.0} ms", times[times.len() / 2], times[times.len() * 95 / 100]);
    }
    println!("{}", wrong.join("\n"));
}

/// Ce que l’écran permet, comme le filtre de la pastille (`Pill::applies`) : une action impossible ne part jamais.
fn possible(action: &str, situation: &str) -> bool {
    let holds = |part: &str| situation.contains(part);
    let told = !holds("présentation : aucune") && !holds("présentation : prête");
    let shown = holds("écran : contenu");
    match action {
        "pause" => holds("présentation : en cours"),
        "resume" | "replay" => told,
        "restart" | "voice" => told || holds("présentation : prête"),
        "start" => told || holds("présentation : prête"),
        "play" | "next" | "previous" | "close" => shown,
        "open" => !shown,
        "meeting_show" | "listen_stop" => holds("écoute : oui"),
        "live_stop" => holds("discussion : oui"),
        "live_start" => holds("discussion : non"),
        "undo" | "reopen" => true,
        _ => true,
    }
}

/// Les traits de `text`, relus du cache quand il les a.
fn cached(cache: Option<&std::path::Path>, text: &str, read: &mut impl FnMut(&str) -> model::Read) -> Vec<f32> {
    let kept = cache.map(|dir| dir.join(format!("{:x}", sha2::Sha256::digest(text.as_bytes()))));
    if let Some(bytes) = kept.as_ref().and_then(|file| std::fs::read(file).ok()) {
        return bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    }
    let features = read(text).features;
    if let Some(file) = kept {
        std::fs::write(file, features.iter().flat_map(|value| value.to_le_bytes()).collect::<Vec<_>>()).unwrap();
    }
    features
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(dir).unwrap().flatten().flat_map(|entry| if entry.path().is_dir() { walk(&entry.path()) } else { vec![entry.path()] }).collect()
}
