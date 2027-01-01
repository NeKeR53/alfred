//! La couche de décision (AP-174) : sa table, ses phrases, et sa mesure avec le vrai modèle (à la main).

use std::collections::HashSet;
use std::time::Instant;

use serde_json::Value;
use sha2::Digest;

use super::super::store::{Report, Trained};
use super::super::tete::head::Head;
use super::*;
use crate::ai::learned::head::Shape;
use crate::ai::learned::{calibrate, model};

const LANGUAGES: [&str; 5] = ["fr", "en", "de", "es", "it"];

/// Le corpus des ordres et des pièges : jamais vu à l’apprentissage. (langue, ordre attendu ou `None`, phrase, de côté)
/// `video` : avec les cas d’une vidéo devant, pour sa tête.
fn corpus(video: bool) -> Vec<(String, Option<String>, String, bool)> {
    let corpus: Value = serde_json::from_str(include_str!("../../pill/orders_corpus.json")).unwrap();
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
    for (lang, orders) in corpus["video_orders"].as_object().unwrap().iter().filter(|_| video) {
        for (order, list) in orders.as_object().unwrap() {
            add(lang, Some(&format!("devant:{order}")), list);
        }
    }
    for (lang, list) in corpus["video_traps"].as_object().unwrap().iter().filter(|_| video) {
        add(lang, Some("devant:piège"), list);
    }
    let desk: Value = serde_json::from_str(include_str!("../../desk/pieges.json")).unwrap();
    for (at, trap) in desk.as_array().into_iter().flatten().enumerate() {
        let text = |key: &str| trap[key].as_str().unwrap_or_default().to_string();
        phrases.push((text("lang"), None, text("text"), trap["cote"] == true || at % 4 == 3));
    }
    // Jamais vu : une phrase qu’on apprend ne mesure rien.
    let normal = crate::ai::learned::store::normal;
    let learned: HashSet<String> = if video { video_starts() } else { starts() }.iter().map(|example| normal(example.text.lines().next().unwrap_or_default())).collect();
    phrases.retain(|(_, _, said, _)| !learned.contains(&normal(said)));
    phrases
}

/// L’action de la table et la situation d’un ordre du corpus.
fn expected(order: &str) -> (&'static str, &'static str) {
    match order {
        "devant:video_play" | "devant:resume" => ("resume", STOPPED),
        "devant:pause" => ("pause", PLAYING),
        "devant:video_forward" => ("video_forward", PLAYING),
        "devant:video_back" => ("video_back", PLAYING),
        "devant:video_seek" | "devant:video_end" => ("video_seek", STOPPED),
        "devant:video_rewatch" => ("video_rewatch", PLAYING),
        "devant:video_show" => ("video_show", PLAYING),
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

/// Verrouiller demande que la phrase parle de l’ordinateur.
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
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    assert_eq!(remembered(&state, &read_text("avance donc", TELLING)), None);
    crate::ai::learned::learn(&state, ID, &read_text("avance donc", TELLING), "next", Source::Alfred).unwrap();
    crate::ai::learned::learn(&state, ID, &read_text("Avance donc", PAUSED), AGENT, Source::Correction).unwrap();
    assert_eq!(remembered(&state, &read_text("avance donc", TELLING)).as_deref(), Some(AGENT));
}

/// Au moins quarante façons françaises différentes par action, politesses ôtées : des mots collés devant ou derrière une
/// même phrase n’en font pas une autre.
#[test]
fn each_action_has_its_phrases_in_five_languages() {
    let bare = |said: &str| crate::pill::orders::bare(said);
    let mut short = Vec::new();
    for (id, ..) in ACTIONS {
        let languages = written().get(*id).unwrap_or_else(|| panic!("{id} sans phrases"));
        for lang in LANGUAGES {
            let mut said: HashSet<String> = languages.get(lang).into_iter().flatten().map(|said| bare(said)).collect();
            said.extend(desk_phrases().iter().filter(|(action, language, _)| action == id && language == lang).map(|(.., said)| bare(said)));
            if said.len() < if *id == AGENT { 0 } else if lang == "fr" { 40 } else { 12 } {
                short.push(format!("{id} {lang} : {}", said.len()));
            }
        }
        if *id == AGENT {
            for lang in LANGUAGES {
                let count = languages.get(lang).map_or(0, |list| list.iter().map(|said| bare(said)).collect::<HashSet<_>>().len());
                assert!(count >= if lang == "fr" { 400 } else { 60 }, "demandes pour l’agent, {lang} : {count}");
            }
        }
    }
    assert!(short.is_empty(), "{short:?}");
    // Chaque action a son ordre, avec un numéro, un niveau ou une durée quand il en faut.
    for (id, ..) in ACTIONS.iter().filter(|(id, ..)| *id != AGENT) {
        let said = match *id {
            "play" => "joue la slide 4",
            "volume_set" | "brightness_set" => "mets 40",
            "timer" | "reminder" => "dans dix minutes",
            "app_open" => "ouvre Safari",
            "video_seek" => "à deux minutes",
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
    const NAMES: &str = "Alfred Alfa Alpha Amazon Aperçu Atlas Bloc Bretagne Calculette Calendrier Chrome Discord Documents Excel Factures Figma Finder Firefox GitHub Go Jira Keynote Lisbonne Lyon Mac Mail Mails Musique Notas Note Notes Noël Outlook Pages Photos Photoshop Plans PowerPoint Pérou Réglages Rome Safari April German March Saturday Slack Spanish Spotify Teams Terminal Terminale Thursday Tokyo WhatsApp Word YouTube Zoom Visual Studio Jardinage Gardening Giardinaggio Jardinería Badminton Montréal Pâques";
    let desk = include_str!("../../desk/phrases.json");
    let written = written().values().flat_map(|languages| languages.iter().flat_map(|(language, list)| list.iter().map(move |said| (language.as_str(), said.as_str()))));
    let desk_said = desk_phrases().iter().map(|(_, language, said)| (language.as_str(), said.as_str()));
    let traps = VIDEO_TRAPS.lines().filter_map(|line| line.split_once(": ")).flat_map(|(language, list)| list.split('|').map(move |said| (language, said)));
    let mut found = Vec::new();
    for (language, said) in written.chain(desk_said).chain(traps) {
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

#[test]
fn an_impossible_action_neither_wins_nor_weighs() {
    // Rien n’est raconté : « reprends » vise la musique, et la confiance ne se perd pas sur le récit.
    let (choice, confidence) = choose([("resume", 0.5), ("music_resume", 0.4), (AGENT, 0.1)], NOTHING);
    assert_eq!(choice, "music_resume");
    assert!((confidence - 0.8).abs() < 1e-9);
    assert_eq!(choose([("resume", 0.5), ("music_resume", 0.4), (AGENT, 0.1)], PAUSED).0, "resume");
    // Presque tout sur l’impossible : ce qui reste n’est que du bruit, l’agent lit.
    assert_eq!(choose([("pause", 0.99), ("hush", 0.008), (AGENT, 0.002)], NOTHING), (AGENT, 0.0));
}

/// Chaque niveau de risque demande plus que le précédent.
#[test]
fn a_riskier_action_asks_for_more() {
    assert!(Risk::Light.threshold() < Risk::Annoying.threshold() && Risk::Annoying.threshold() < Risk::Strong.threshold());
    let risk = |wanted: &str| ACTIONS.iter().find(|(id, ..)| *id == wanted).unwrap().2;
    assert_eq!((risk("next"), risk("close_all"), risk("lock"), risk("stop_work")), (Risk::Light, Risk::Annoying, Risk::Strong, Risk::Strong));
}

/// La tête repliée et son format court rendent les mêmes probabilités.
#[test]
fn a_folded_head_answers_the_same() {
    let labels: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
    let x: Vec<Vec<f32>> = (0..60).map(|i| (0..40).map(|j| ((i * 7 + j * 3) % 11) as f32 + if j == i % 3 { 9.0 } else { 0.0 }).collect()).collect();
    let y: Vec<usize> = (0..60).map(|i| i % 3).collect();
    let head = Head::fit_with(&labels, &x, &y, &vec![1.0; 60], SHAPE).unwrap();
    let trained = Trained { asked: definition().asked(), head: Some(head.clone()), calibration: None, report: Report::default() };
    let read = unpack(&pack(&trained)).unwrap();
    assert_eq!(read.asked, trained.asked);
    let folded = read.head.unwrap();
    assert_eq!(folded, head.folded());
    for row in &x {
        for (one, two) in head.predict(row).unwrap().iter().zip(folded.predict(row).unwrap()) {
            assert!((one - two).abs() < 1e-3, "{one} {two}");
        }
    }
}

/// « Non, pas ça » vaut pour une lecture très proche, jamais pour une autre.
#[test]
fn a_correction_reaches_a_very_close_reading_only() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let trained = shipped().unwrap();
    let width = trained.head.as_ref().unwrap().width;
    let reading = |seed: usize, nudge: f32| -> Vec<f32> {
        let head = trained.head.as_ref().unwrap();
        (0..width).map(|at| head.mu[at] + head.sd[at] * ((((at * 31 + seed * 17) % 13) as f32 - 6.0) / 4.0 + nudge * ((at % 3) as f32 - 1.0))).collect()
    };
    let keep = |text: &str, features: Vec<f32>| {
        let engine = crate::ai::learned::vega::EngineAnswer { probs: Vec::new(), confidence: 0.0, set: None, abstain: false, unbound: false, steps: 0, energy: 0.0 };
        crate::ai::learned::keep_read(&state, ID, store::read_key(&trained.asked, text), store::Kept { features, engine }).unwrap();
    };
    let said = |words: &str| read_text(words, TELLING);
    keep(&said("avance donc"), reading(1, 0.0));
    keep(&said("avance donc un peu"), reading(1, 0.1));
    keep(&said("envoie le devis"), reading(5, 0.0));
    assert!(!corrected_nearby(&state, ID, &said("avance donc un peu")), "rien de corrigé");
    crate::ai::learned::learn(&state, ID, &said("avance donc"), AGENT, Source::Correction).unwrap();
    assert!(corrected_nearby(&state, ID, &said("avance donc un peu")));
    assert!(!corrected_nearby(&state, ID, &said("envoie le devis")));
}

/// La tête livrée correspond aux phrases de départ d’aujourd’hui : sinon, la refaire (`laya_learns_the_actions`).
#[test]
fn the_shipped_head_is_made_of_the_start_phrases() {
    let shipped = shipped().expect("tête livrée illisible");
    assert_eq!(shipped.asked, definition().asked());
    assert_eq!(shipped.report.start_key, crate::ai::learned::start_key(&starts()), "phrases changées : refaire la tête");
    assert!(shipped.report.served && shipped.head.is_some());
    assert!(include_bytes!("actions_tete.bin").len() < 3_000_000, "tête trop lourde");
    // Devant une vidéo (AP-179) : sa tête, ses phrases, ses choix.
    let video = shipped_video().expect("tête de la vidéo illisible");
    assert_eq!(video.asked, video_definition().asked());
    assert_eq!(video.report.start_key, crate::ai::learned::start_key(&video_starts()), "phrases de la vidéo changées : refaire sa tête (ALFRED_LAYA_VIDEO=1)");
    assert!(video.report.served && video.head.is_some());
    assert!(include_bytes!("actions_tete_video.bin").len() < 3_000_000, "tête trop lourde");
    assert_eq!(id_of(&read_text("pause", PLAYING)), VIDEO_ID);
    assert_eq!(id_of(&read_text("pause", TELLING)), ID);
    assert!(crate::pill::orders::of_action("video_forward", "avance le point de deux jours", &[]).is_none());
    assert!(crate::pill::orders::of_action("video_forward", "avance d’une minute", &[]).is_some());
}

/// Le réglage de la tête des actions, essayé sur les phrases mises de côté (AP-177).
const SHAPE: Shape = Shape { axes: 512, axes_rows: 3_000, l2: 1e-2, iterations: 400 };

/// Un cas jugé : ce qui était attendu, ce que Laya ferait.
struct Outcome {
    set: &'static str,
    lang: String,
    want: &'static str,
    said: String,
    situation: &'static str,
    by_rules: bool,
    choice: &'static str,
    confidence: f64,
}

impl Outcome {
    /// Ce que la pastille ferait par Laya seule, les seuils haussés de `raise`.
    fn done(&self, raise: f64) -> Option<&'static str> {
        let risk = ACTIONS.iter().find(|(id, ..)| *id == self.choice)?.2;
        let text = read_text(&self.said, self.situation);
        (self.choice != AGENT && self.confidence >= (risk.threshold() + raise).min(0.999) && (self.choice != "lock" || names_computer(&text))).then_some(self.choice)
    }
}

/// Apprend la tête livrée avec le vrai modèle, l’écrit, et mesure : les phrases mises de côté avec une tête qui ne les a
/// pas vues, puis le corpus avec la tête livrée. À la main :
/// `ALFRED_LAYA_GGUF=… ALFRED_LAYA_ENGINE=… ALFRED_LAYA_CACHE=… cargo test --lib laya_learns_the_actions -- --ignored --nocapture`
/// Avec `ALFRED_LAYA_VIDEO=1` : la tête d’une vidéo devant (AP-179), dans son fichier.
#[test]
#[ignore]
fn laya_learns_the_actions() {
    let env = |name: &str| std::path::PathBuf::from(std::env::var(name).unwrap_or_else(|_| panic!("{name} manque")));
    let mut laya = model::Laya::load(&env("ALFRED_LAYA_GGUF"), &env("ALFRED_LAYA_ENGINE"), std::env::var("ALFRED_LAYA_CPU").is_ok()).unwrap();
    let video = std::env::var("ALFRED_LAYA_VIDEO").is_ok();
    let asked = if video { video_definition() } else { definition() }.asked();
    let labels = asked.labels.clone();
    let mut read = |text: &str| laya.read(text, &asked.question()).unwrap();
    // Les lectures sont gardées (`ALFRED_LAYA_CACHE`, un fichier par phrase) : un nouvel essai ne les refait pas.
    let cache = std::env::var("ALFRED_LAYA_CACHE").ok().map(std::path::PathBuf::from);
    let starts = if video { video_starts() } else { starts() };
    let began = Instant::now();
    let x: Vec<Vec<f32>> = starts.iter().map(|example| cached(cache.as_deref(), &example.text, &mut read)).collect();
    println!("{} exemples lus en {:.0} s", starts.len(), began.elapsed().as_secs_f32());
    let y: Vec<usize> = starts.iter().map(|example| labels.iter().position(|label| *label == example.label).unwrap()).collect();
    let weights: Vec<f32> = starts.iter().map(|example| example.weight).collect();
    let phrases: Vec<_> = phrases().into_iter().filter(|(id, ..)| video || !of_video(id)).collect();
    let mut held: Vec<bool> = phrases.iter().map(|(action, language, said)| held_out(action, language, said)).collect();
    // Les phrases rapprises devant une vidéo viennent après : mise de côté, une phrase l’est aussi devant elle.
    let apart: HashSet<&str> = phrases.iter().zip(&held).filter(|(_, held)| **held).map(|((.., said), _)| said.as_str()).collect();
    held.extend(starts[phrases.len()..].iter().map(|example| apart.contains(example.text.lines().next().unwrap_or_default())));
    let kept = |all: &[Vec<f32>]| all.iter().zip(&held).filter(|(_, held)| !**held).map(|(row, _)| row.clone()).collect::<Vec<_>>();
    let pick = |all: &[usize]| all.iter().zip(&held).filter(|(_, held)| !**held).map(|(value, _)| *value).collect::<Vec<_>>();
    let kept_weights: Vec<f32> = weights.iter().zip(&held).filter(|(_, held)| !**held).map(|(weight, _)| *weight).collect();

    let began = Instant::now();
    let measured = Head::fit_with(&labels, &kept(&x), &pick(&y), &kept_weights, SHAPE).unwrap();
    let rows: Vec<(Vec<f64>, usize)> = (0..x.len()).filter(|at| held[*at]).map(|at| (measured.predict(&x[at]).unwrap(), y[at])).collect();
    let right = rows.iter().filter(|(probs, label)| crate::ai::learned::vega::argmax(probs) == *label).count();
    let calibration = calibrate::calibrate(&labels, &rows).unwrap();
    println!("tête de mesure en {:.0} s : {right}/{} mises de côté justes au premier choix, température {}", began.elapsed().as_secs_f32(), rows.len(), calibration.temperature);

    let began = Instant::now();
    let head = Head::fit_with(&labels, &x, &y, &weights, SHAPE).unwrap();
    println!("tête livrée en {:.0} s", began.elapsed().as_secs_f32());
    let folded = head.folded();
    let mut gap = 0.0f64;
    for row in x.iter().step_by(17) {
        gap = head.predict(row).unwrap().iter().zip(folded.predict(row).unwrap()).map(|(a, b)| (a - b).abs()).fold(gap, f64::max);
    }
    println!("tête repliée : écart au plus {gap:.2e}");
    assert!(gap < 1e-3);
    let report = Report {
        examples: starts.len(),
        start: starts.len(),
        start_key: crate::ai::learned::start_key(&starts),
        fit_rows: starts.len(),
        calibration_rows: rows.len(),
        cv: Some(right as f64 / rows.len() as f64),
        served: true,
        ..Default::default()
    };
    let trained = Trained { asked: asked.clone(), head: Some(head), calibration: Some(calibration), report };
    let packed = pack(&trained);
    println!("fichier : {} octets", packed.len());
    let file = if video { "actions_tete_video.bin" } else { "actions_tete.bin" };
    std::fs::write(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ai/learned").join(file), &packed).unwrap();
    let shipped = unpack(&packed).unwrap().head.unwrap();

    let mut outcomes = Vec::new();
    let mut times = Vec::new();
    let judge = |head: &Head, features: &[f32], situation: &str| {
        let answer = calibrate::route(head.predict(features).unwrap(), None, None, trained.calibration.as_ref());
        choose(labels.iter().map(String::as_str).zip(answer.probs), situation)
    };
    for (at, (action, language, said)) in phrases.iter().enumerate().filter(|(at, _)| held[*at]) {
        let situation = situation_of(action, said);
        let (choice, confidence) = judge(&measured, &x[at], situation);
        let by_rules = crate::pill::orders::read(said, &[]).is_some();
        let set = if action.starts_with("video_") { "côté vidéo" } else { "côté" };
        outcomes.push(Outcome { set, lang: language.to_string(), want: action, said: said.clone(), situation, by_rules, choice, confidence });
    }
    for (lang, order, said, trap_held) in corpus(video) {
        let trap = order.as_deref() == Some("devant:piège");
        let situations: Vec<&'static str> = match &order {
            _ if trap => vec![PLAYING, STOPPED],
            Some(order) => vec![expected(order).1],
            None if video => vec![NOTHING, TELLING, PAUSED, LISTENING, PLAYING, STOPPED],
            None => vec![NOTHING, TELLING, PAUSED, LISTENING],
        };
        let want = order.as_deref().map_or(AGENT, |order| expected(order).0);
        let video = order.as_deref().is_some_and(|order| order.starts_with("devant:"));
        let by_rules = crate::pill::orders::read(&said, &[]).is_some() || video && crate::pill::media_words::read(&said).is_some();
        let named = match (&order, trap_held) {
            _ if trap => "pièges vidéo",
            (Some(_), _) if video => "ordres vidéo",
            (Some(_), _) => "ordres",
            (None, true) => "pièges durs",
            (None, false) => "pièges",
        };
        for situation in situations {
            // Les pièges d’avant, rejoués devant une vidéo, se comptent à part : les autres chiffres se comparent.
            let set = if order.is_none() && (situation == PLAYING || situation == STOPPED) { "pièges d’avant devant la vidéo" } else { named };
            let began = Instant::now();
            let features = cached(cache.as_deref(), &read_text(&said, situation), &mut read);
            let (choice, confidence) = judge(&shipped, &features, situation);
            times.push(began.elapsed().as_secs_f64() * 1000.0);
            outcomes.push(Outcome { set, lang: lang.clone(), want, said: said.clone(), situation, by_rules, choice, confidence });
        }
    }
    times.sort_by(f64::total_cmp);
    println!("lecture (ou relecture) et tête : médiane {:.1} ms, p95 {:.1} ms", times[times.len() / 2], times[times.len() * 95 / 100]);
    for raise in [-0.2, -0.1, -0.05, 0.0, 0.01, 0.02, 0.05] {
        for set in ["côté", "ordres", "pièges durs", "pièges", "côté vidéo", "ordres vidéo", "pièges vidéo", "pièges d’avant devant la vidéo"] {
            for french in [false, true] {
                // [ordres, bons, mauvaise action, demandes, faux déclenchements, avec les règles]
                let mut line = [0usize; 6];
                for outcome in outcomes.iter().filter(|outcome| outcome.set == set && (!french || outcome.lang == "fr")) {
                    let done = outcome.done(raise);
                    if outcome.want == AGENT {
                        line[3] += 1;
                        line[4] += usize::from(done.is_some() && !(!set.starts_with("côté") && outcome.by_rules));
                    } else {
                        line[0] += 1;
                        line[1] += usize::from(done == Some(outcome.want));
                        line[2] += usize::from(done.is_some_and(|done| done != outcome.want));
                        line[5] += usize::from(outcome.by_rules || done == Some(outcome.want));
                    }
                }
                let [orders, good, bad, requests, triggered, together] = line;
                let lang = if french { "fr" } else { "tout" };
                println!("seuils {raise:+} {set} {lang} : Laya {good}/{orders}, mauvaise action {bad}, règles+Laya {together}/{orders}, faux {triggered}/{requests}");
            }
        }
    }
    let mut wrong: Vec<String> = outcomes
        .iter()
        .filter(|outcome| outcome.done(0.0).is_some_and(|done| done != outcome.want) && !outcome.by_rules)
        .map(|outcome| format!("{} : « {} » attendu {} → {} {:.2}", outcome.set, outcome.said, outcome.want, outcome.choice, outcome.confidence))
        .collect();
    wrong.sort();
    wrong.dedup();
    println!("{}", wrong.join("\n"));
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
        let (choice, confidence) = choose(labels.iter().map(String::as_str).zip(answer.probs), situation);
        times.push(began.elapsed().as_secs_f64() * 1000.0);
        let alone = confident(choice, confidence).filter(|action| *action != "lock" || names_computer(said));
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
                let how = ruled.as_ref().map_or_else(|| format!("{choice} {confidence:.2}"), |order| format!("règle {order:?}"));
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

/// Une famille de tournure : les phrases d’une action, dans une langue, qui commencent par les deux mêmes mots. Une famille
/// sur cinq est mise de côté : elle ne s’apprend pas pendant la mesure, et règle les seuils.
fn held_out(action: &str, language: &str, said: &str) -> bool {
    let bare = crate::pill::orders::bare(said);
    let opening = bare.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
    sha2::Sha256::digest(format!("{action}|{language}|{opening}").as_bytes())[0] % 5 == 0
}

/// Lit, une fois, chaque phrase de départ et chaque cas du corpus, et écrit la liste (`ACTIONS_DUMP`) pour essayer les
/// réglages hors d’Alfred. À la main, avec les variables de `laya_learns_the_actions`.
#[test]
#[ignore]
fn laya_reads_the_actions() {
    let env = |name: &str| std::path::PathBuf::from(std::env::var(name).unwrap_or_else(|_| panic!("{name} manque")));
    let mut cases = Vec::new();
    for (action, language, said) in phrases() {
        let held = held_out(action, language, &said);
        let situation = situation_of(action, &said);
        cases.push(serde_json::json!({"kind": "start", "action": action, "lang": language, "said": said, "held": held, "text": read_text(&said, situation)}));
    }
    for (language, order, said, held) in corpus(true) {
        let situations: Vec<&str> = match &order {
            Some(order) => vec![expected(order).1],
            None => vec![NOTHING, TELLING, PAUSED, LISTENING],
        };
        let want = order.as_deref().map_or(AGENT, |order| expected(order).0);
        let ruled = crate::pill::orders::read(&said, &[]).is_some();
        for situation in situations {
            let kind = if order.is_some() { "order" } else { "trap" };
            cases.push(serde_json::json!({"kind": kind, "action": want, "lang": language, "said": said, "held": held, "ruled": ruled, "text": read_text(&said, situation)}));
        }
    }
    let mut laya = model::Laya::load(&env("ALFRED_LAYA_GGUF"), &env("ALFRED_LAYA_ENGINE"), std::env::var("ALFRED_LAYA_CPU").is_ok()).unwrap();
    let question = video_definition().asked().question();
    let cache = env("ALFRED_LAYA_CACHE");
    let mut read = |text: &str| laya.read(text, &question).unwrap();
    let mut out = String::new();
    let began = Instant::now();
    for (at, case) in cases.iter_mut().enumerate() {
        let text = case["text"].as_str().unwrap().to_string();
        cached(Some(&cache), &text, &mut read);
        case["key"] = format!("{:x}", sha2::Sha256::digest(text.as_bytes())).into();
        out.push_str(&case.to_string());
        out.push('\n');
        if at % 1000 == 0 {
            eprintln!("{at} en {:.0} s", began.elapsed().as_secs_f32());
        }
    }
    std::fs::write(env("ACTIONS_DUMP"), out).unwrap();
    eprintln!("{} cas en {:.0} s", cases.len(), began.elapsed().as_secs_f32());
}
