


use std::collections::BTreeMap;
use std::time::Instant;
use serde_json::{json, Value};
use super::super::questions;
use super::super::{Effect, Pill};
use super::*;
use crate::accounts::clients::testing::test_state;

const CORPUS: &str = include_str!("orders_corpus.json");

/// Les états de l’écran où chaque phrase est jouée.
/// La bibliothèque de voix des essais.
fn library() -> Vec<crate::voice::LibraryVoice> {
    ["Ma voix", "Claire"].iter().enumerate().map(|(at, name)| crate::voice::LibraryVoice { id: format!("v{at}"), name: (*name).into(), text: String::new(), seconds: 1.0, created_at: 0 }).collect()
}

const STATES: &[&str] = &["rien", "vue", "recit", "recit_pause", "reunion", "pile", "accord", "ecoute", "video", "video_pause"];

fn shows(say: bool) -> questions::Question {
    let slide = |n: usize| {
        let mut show = json!({ "label": format!("Diapo {n}"), "body": "Le point." });
        if say {
            show["say"] = json!([format!("Voici la diapo {n}. Elle dit un point important du projet.")]);
        }
        json!({ "id": n.to_string(), "title": format!("Point {n}"), "show": show })
    };
    let items: Vec<Value> = (1..=12).map(slide).collect();
    questions::parse(&json!({ "question": "Revue", "items": items }), "c1", "Mails", 1).unwrap()
}

fn announced(pill: &mut Pill, title: &str) -> String {
    let id = pill.announce_text("agent:mails", Some("Mails"), title, "Une ligne.\nUne autre.").unwrap();
    pill.told(super::super::Report { title: Some(title.into()), content: Some(id.clone()), asked_to_see: true, ..super::super::Report::of("agent:mails", "Une ligne.") });
    id
}

fn approval() -> questions::Question {
    let mut question = questions::parse(&json!({ "question": "Publier la page ?", "choices": ["Plus tard"] }), "c9", "Builder", 1).unwrap();
    let option = |id: &str, kind: &str| crate::pill::question::ApprovalOption { id: id.into(), kind: kind.into() };
    question.approval = Some(crate::pill::question::Approval { id: "a1".into(), detail: String::new(), options: vec![option("once", "allow"), option("no", "deny")] });
    question
}

/// Un écran dans l’état `name`. Une annonce attend toujours dans l’icône, sauf devant ce qui est ouvert.
fn state_of(name: &str) -> Pill {
    let mut pill = Pill::default();
    pill.voices = library();
    announced(&mut pill, "Bilan de mars");
    match name {
        "vue" | "recit" | "recit_pause" => {
            let question = shows(name != "vue");
            pill.enqueue(question.clone()).unwrap();
            let front = question.front().unwrap();
            pill.show(&question.id, &front).unwrap();
            pill.browse(&Browse::Item("2".into()));
            pill.follow_tale();
            if name == "recit_pause" {
                pill.tale_pause();
            }
        }
        "reunion" => {
            pill.records("m1", "Point", super::super::hearing::Mic::On);
            pill.enlarge("m1", None);
        }
        "pile" => {
            announced(&mut pill, "Devis du portail");
            pill.open_stack(None);
        }
        "accord" => {
            pill.enqueue(approval()).unwrap();
        }
        "ecoute" => {
            pill.records("m1", "Point", super::super::hearing::Mic::On);
            pill.live_since = Some(Instant::now());
        }
        "video" | "video_pause" => {
            let film = json!({ "question": "Démo", "items": [{ "id": "1", "title": "Démo", "show": { "label": "Démo", "file": "/tmp/essai/demo.mp4" } }] });
            let question = questions::parse(&film, "c1", "Mails", 1).unwrap();
            pill.enqueue(question.clone()).unwrap();
            pill.show(&question.id, "1").unwrap();
            if name == "video" {
                pill.media_play();
            }
        }
        _ => {}
    }
    pill
}

/// Les ordres d’une vidéo devant (AP-179), lus par les règles, en lecture et en pause ; et leurs pièges.
#[test]
fn a_video_is_driven_by_its_words_and_no_trap_touches_it() {
    let corpus: Value = serde_json::from_str(CORPUS).unwrap();
    let (mut read, mut all, mut wrong) = (0, 0, Vec::new());
    for state in ["video", "video_pause"] {
        for (_, list) in corpus["video_traps"].as_object().unwrap() {
            for said in list.as_array().unwrap().iter().filter_map(Value::as_str) {
                let mut pill = state_of(state);
                let before = (pill.preview.clone(), pill.media_view());
                if pill.ordered(said, false).is_some() || before != (pill.preview.clone(), pill.media_view()) {
                    wrong.push(format!("{state} : « {said} »"));
                }
            }
        }
        for (_, orders) in corpus["video_orders"].as_object().unwrap() {
            for (order, list) in orders.as_object().unwrap() {
                for said in list.as_array().unwrap().iter().filter_map(Value::as_str) {
                    let found = super::super::media_words::read(said).map(|order| id(&order));
                    let found = found.map(|found| if found == "video_link" { "video_play" } else { found });
                    all += 1;
                    read += usize::from(found == Some(order.as_str()));
                    if found.is_some_and(|found| found != order) {
                        wrong.push(format!("« {said} » : {found:?} au lieu de {order}"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    println!("ordres de vidéo lus par les règles : {read}/{all}");
    assert!(read * 100 >= all * 80, "{read}/{all}");
}

/// L’identifiant d’un ordre dans le corpus.
fn id(order: &Order) -> &'static str {
    match order {
        Order::Next => "next",
        Order::Previous => "previous",
        Order::First => "first",
        Order::Last => "last",
        Order::Page(_) => "page",
        Order::Show(_) => "show",
        Order::Pause => "pause",
        Order::Resume => "resume",
        Order::Restart => "restart",
        Order::Replay => "replay",
        Order::Start => "start",
        Order::Stop => "stop",
        Order::StopTale => "stop_tale",
        Order::Open => "open",
        Order::Reopen => "reopen",
        Order::Close(_) => "close",
        Order::CloseAll => "close_all",
        Order::ShowStack => "show_stack",
        Order::Hush => "hush",
        Order::ListenStart => "listen_start",
        Order::ListenStop => "listen_stop",
        Order::ShowMeeting => "show_meeting",
        Order::StartConversation => "start_conversation",
        Order::StopConversation => "stop_conversation",
        Order::Retell(_) => "retell",
        Order::OpenApp { .. } => "open_app",
        Order::Desk(_) => "desk",
        Order::Undo => "undo",
        Order::Running => "running",
        Order::StopWork => "stop_work",
        Order::Settings => "settings",
        Order::Play => "video_play",
        Order::Rewatch => "video_rewatch",
        Order::SeekTo(_) => "video_seek",
        Order::Skip(by) if *by > 0 => "video_forward",
        Order::Skip(_) => "video_back",
        Order::SeekEnd => "video_end",
        Order::BackToShow => "video_show",
        Order::LinkedVideo => "video_link",
        Order::Notice(_) => "notice",
    }
}

/// L’écran où cet ordre a un sens, pour compter ce qui se fait sans modèle.
fn where_it_makes_sense(order: &str) -> Pill {
    match order {
        "next" | "previous" | "first" | "last" | "page" => state_of("vue"),
        "pause" | "resume" | "replay" | "restart" | "start" | "stop" | "stop_tale" => {
            let mut pill = state_of(if order == "resume" { "recit_pause" } else { "recit" });
            pill.tale_done();
            pill.follow_tale();
            pill
        }
        "close" => state_of("reunion"),
        "close_all" => state_of("vue"),
        "listen_stop" | "stop_conversation" | "show_meeting" => state_of("ecoute"),
        "retell" => state_of("recit"),
        "reopen" => {
            let mut pill = state_of("vue");
            pill.close_preview();
            pill
        }
        _ => state_of("rien"),
    }
}

/// Une phrase du corpus : langue, ordre attendu (`None` : un piège), texte, mise de côté.
struct Phrase {
    lang: String,
    order: Option<String>,
    said: String,
    held: bool,
}

fn corpus() -> Vec<Phrase> {
    let corpus: Value = serde_json::from_str(CORPUS).unwrap();
    let mut phrases = Vec::new();
    // Une sur quatre est mise de côté.
    let mut add = |lang: &str, order: Option<&str>, list: &Value| {
        for (at, said) in list.as_array().unwrap().iter().enumerate() {
            phrases.push(Phrase { lang: lang.into(), order: order.map(str::to_string), said: said.as_str().unwrap().into(), held: at % 4 == 3 });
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

/// Ces mots se font-ils sans modèle sur cet écran ?
fn local(mut pill: Pill, said: &str) -> bool {
    !matches!(pill.route(said), Effect::Send { .. })
}

#[test]
fn no_trap_ever_triggers_and_orders_are_recognized() {
    let phrases = corpus();
    let (orders, traps): (Vec<&Phrase>, Vec<&Phrase>) = phrases.iter().partition(|phrase| phrase.order.is_some());
    assert!(orders.len() >= 250 && orders.iter().filter(|phrase| phrase.lang == "fr").count() >= 150, "{}", orders.len());
    assert!(traps.len() >= 400, "{}", traps.len());
    let mut wrong = Vec::new();
    for state in STATES {
        let mut pill = state_of(state);
        for trap in &traps {
            if let Some(read) = read(&trap.said, &library()).filter(|read| pill.applies(&read.order, true)) {
                wrong.push(format!("{state} : « {} » → {:?}", trap.said, read.order));
            }
            // Le chemin entier : aucun piège ne change ce qui est à l’écran.
            let before = (pill.preview.clone(), pill.meeting.clone(), pill.stack_seen(), pill.recording_meeting());
            assert!(pill.ordered(&trap.said, true).is_none(), "{state} : « {} »", trap.said);
            assert_eq!(before, (pill.preview.clone(), pill.meeting.clone(), pill.stack_seen(), pill.recording_meeting()), "{}", trap.said);
        }
    }
    assert!(wrong.is_empty(), "faux déclenchements :\n{}", wrong.join("\n"));

    // [mise de côté][reconnu par la lecture, fait sans modèle, total]
    let mut counts = [[0usize; 3]; 2];
    let mut missed = Vec::new();
    for phrase in &orders {
        let expected = phrase.order.as_deref().unwrap();
        let read = read(&phrase.said, &library()).map(|read| id(&read.order));
        if let Some(read) = read {
            // « Lance » dit aussi « reprends » ; « reprends depuis le début » est un retour au début.
            assert!(read == expected, "« {} » : {read} au lieu de {expected}", phrase.said);
        }
        let done = local(where_it_makes_sense(expected), &phrase.said);
        let held = usize::from(phrase.held);
        counts[held][0] += usize::from(read == Some(expected));
        counts[held][1] += usize::from(done);
        counts[held][2] += 1;
        if !done {
            missed.push(format!("{}{} [{}] « {} »", if phrase.held { "(côté) " } else { "" }, expected, phrase.lang, phrase.said));
        }
    }
    let rate = |part: usize, all: usize| 100.0 * part as f64 / all as f64;
    for (name, [read, done, all]) in ["réglage", "mise de côté"].iter().zip(counts) {
        println!("{name} : {all} ordres, lus {read} ({:.1} %), faits sans modèle {done} ({:.1} %)", rate(read, all), rate(done, all));
    }
    println!("pièges : {} × {} états, 0 faux déclenchement", traps.len(), STATES.len());
    // La part mise de côté ne se regarde pas pendant le réglage : ses phrases manquées ne s’affichent pas.
    println!("manqués (réglage) :\n{}", missed.iter().filter(|line| !line.starts_with("(côté)")).cloned().collect::<Vec<_>>().join("\n"));
    let done: usize = counts.iter().map(|count| count[1]).sum();
    assert!(rate(done, orders.len()) >= 90.0, "{done}/{}", orders.len());
}

/// `ORDERS_LIST=phrases.jsonl cargo test --lib orders_on_a_list -- --ignored --nocapture` : une phrase JSON par ligne. Seuls
/// des nombres sortent.
#[test]
#[ignore = "lit un fichier donné par ORDERS_LIST"]
fn orders_on_a_list() {
    let path = std::env::var("ORDERS_LIST").expect("ORDERS_LIST : le chemin du fichier");
    let text = std::fs::read_to_string(path).expect("fichier illisible");
    let phrases: Vec<String> = text.lines().filter(|line| !line.trim().is_empty()).filter_map(|line| serde_json::from_str(line).ok()).collect();
    println!("phrases lues : {}", phrases.len());
    let mut read_by_kind: BTreeMap<&str, usize> = BTreeMap::new();
    for said in &phrases {
        if let Some(read) = read(said, &library()) {
            *read_by_kind.entry(id(&read.order)).or_default() += 1;
        }
    }
    println!("ordres reconnus par type : {read_by_kind:?}");
    for state in STATES {
        let pill = state_of(state);
        let mut by_kind: BTreeMap<&str, usize> = BTreeMap::new();
        for said in &phrases {
            if let Some(read) = read(said, &library()).filter(|read| !pill.read_by_rules(said) && pill.applies(&read.order, false)) {
                *by_kind.entry(id(&read.order)).or_default() += 1;
            }
        }
        println!("{state} : {} faits, {by_kind:?}", by_kind.values().sum::<usize>());
    }
}

/// Temps de `read` + `make` jusqu’à l’état publié, 200 passages par ordre ; et, pour les mêmes phrases, ce que faisait le
/// code d’avant (sans ordres) : fait tout de suite, ou parti au modèle.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "mesure, à lancer seule"]
async fn measure_the_orders() {
    let (state, _dir) = test_state();
    let cases: &[(&str, &str)] = &[
        ("next", "tu peux passer à la suivante"),
        ("previous", "la diapo d'avant"),
        ("first", "reviens au début"),
        ("last", "va à la fin"),
        ("page", "va à la slide 4"),
        ("page", "tu peux aller à la page trois"),
        ("pause", "mets pause"),
        ("resume", "on reprend"),
        ("restart", "recommence du début"),
        ("start", "vas-y lance"),
        ("stop", "stop"),
        ("stop_tale", "arrête le récit"),
        ("open", "ouvre la dernière annonce"),
        ("reopen", "rouvre ce que j'ai fermé"),
        ("close", "ferme-moi ça"),
        ("close_all", "tu peux tout fermer"),
        ("show_stack", "montre la pile"),
        ("hush", "tais-toi"),
        ("listen_start", "commence à écouter la réunion"),
        ("listen_stop", "tu peux arrêter d'écouter"),
        ("show_meeting", "montre la réunion en grand"),
        ("stop_conversation", "arrête la conversation continue"),
    ];
    println!("| ordre | phrase | avant | après | médiane | p95 |");
    for (order, said) in cases {
        let before = OFF.with(|off| {
            off.set(true);
            let done = local(where_it_makes_sense(order), said);
            off.set(false);
            done
        });
        let after = local(where_it_makes_sense(order), said);
        let mut times = Vec::new();
        for _ in 0..200 {
            *super::super::pill() = where_it_makes_sense(order);
            let start = Instant::now();
            let found = read(said, &library()).unwrap_or_else(|| panic!("{said}")).order;
            // Ce qui ouvre le micro ou parle à la voix ne s’exécute pas ici : jusqu’à l’état seulement.
            if matches!(found, Order::Hush | Order::ListenStart | Order::ListenStop | Order::StopConversation | Order::Stop | Order::StopTale | Order::ShowMeeting) {
                super::super::pill().apply(&found);
                super::super::publish(&state, false);
            } else {
                make(&state, &found).await;
            }
            times.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        times.sort_by(f64::total_cmp);
        let word = |local: bool| if local { "tout de suite" } else { "au modèle" };
        println!("| {order} | {said} | {} | {} | {:.3} ms | {:.3} ms |", word(before), word(after), times[100], times[190]);
    }
}

#[test]
fn the_state_of_the_screen_decides() {
    // « Stop » : pause pendant un récit, voix coupée hors récit, rien sinon.
    let mut pill = state_of("recit");
    assert_eq!(pill.route("stop"), Effect::None);
    assert_eq!(pill.telling().unwrap().state, "paused");
    assert_eq!(state_of("rien").ordered("stop", true), Some(Effect::Order(Order::Hush)));
    assert!(state_of("rien").ordered("arrête", false).is_none());
    // « Pose » n’est « pause » que pendant un récit.
    assert_eq!(state_of("recit").route("pose"), Effect::None);
    assert!(state_of("vue").ordered("pose", false).is_none());
    // « Ouvre » seul n’agit que si une annonce attend.
    assert!(Pill::default().ordered("ouvre", false).is_none());
    let mut waiting = state_of("rien");
    assert_eq!(waiting.route("tu peux ouvrir ça"), Effect::None);
    assert!(waiting.preview.is_some());
    // « Ferme » devant la réunion en grand la ferme ; « rouvre » la rend.
    let mut meeting = state_of("reunion");
    assert_eq!(meeting.route("ferme-moi ça"), Effect::None);
    assert!(meeting.meeting.is_none());
    assert_eq!(meeting.route("rouvre ça"), Effect::Order(Order::ShowMeeting));
    assert!(meeting.meeting.is_some());
    // « Ferme la présentation » : arrêt et fermeture.
    let mut tale = state_of("recit");
    assert_eq!(tale.route("ferme la présentation"), Effect::Order(Order::Hush));
    assert!(tale.preview.is_none());
    // Devant un accord en attente, « stop » refuse, comme avant.
    let mut asked = state_of("accord");
    assert!(matches!(asked.route("stop"), Effect::Approval { option, .. } if option == "no"));
    // L’écoute : une forme complète seulement.
    assert_eq!(state_of("rien").route("lance l’écoute"), Effect::Order(Order::ListenStart));
    assert!(read("écoute", &[]).is_none() && read("lance la réunion", &[]).is_none());
}

/// Un mot non reconnu ne ferme plus la vue d’un contenu qui n’attend rien.
#[test]
fn an_unknown_word_keeps_the_view() {
    let mut pill = state_of("vue");
    let before = pill.preview.clone();
    let effect = pill.route("et le budget, il en dit quoi ?");
    assert!(matches!(&effect, Effect::Send { question: None, text, .. } if text.contains("le budget")), "{effect:?}");
    assert_eq!(pill.preview, before);
}

/// Les phrases vraiment dites, chacune sur son écran, par les règles seules.
#[test]
fn the_phrases_really_said_are_done_at_once() {
    let cases: &[(&str, &str, Order)] = &[
        ("recit_pause", "Relance la présentation avec ma voix. Go, fais-le.", Order::Retell("ma voix".into())),
        ("recit_pause", "Relance", Order::Start),
        ("rien", "Ok Alfred, lance la présentation", Order::Restart),
        ("rien", "Lance une discussion en continu", Order::StartConversation),
        ("recit_pause", "Reviens au début, relance la slide 1 depuis le début", Order::Page(1)),
        ("recit_pause", "Juste le stop, reviens au début, relance la slide 1 depuis le début", Order::Page(1)),
        ("recit", "joue la slide 4", Order::Page(4)),
        ("recit", "joue la slide 3", Order::Page(3)),
    ];
    for (state, said, expected) in cases {
        let pill = state_of(state);
        let read = read(said, &library()).map(|read| read.order);
        assert_eq!(read.as_ref(), Some(expected), "{state} : {said}");
        // Sans annonce en attente, « lance la présentation » passe par l’agent, qui la prépare.
        assert!(*state == "rien" || pill.applies(expected, false), "{state} : {said}");
    }
}

/// « Recommence » redit la diapo de devant depuis son premier mot, en pause ou non ; « reviens au début » va à la première.
#[test]
fn a_slide_is_told_again_from_its_first_word() {
    for said in ["recommence", "depuis le début", "redis ça", "relance la 2 depuis le début", "relance la slide 2"] {
        let mut pill = state_of("recit_pause");
        assert_eq!(pill.route(said), Effect::None, "{said}");
        let told = pill.telling().unwrap();
        assert!(told.text.starts_with("Voici la diapo 2") && told.said == 0 && told.state != "paused", "{said} : {}", told.state);
    }
    for said in ["Reviens au début, relance la slide 1 depuis le début", "reviens au début", "relance la 1", "recommence la présentation"] {
        let mut pill = state_of("recit_pause");
        pill.tale_jump(0);
        pill.tale_pause();
        assert_eq!(pill.route(said), Effect::None, "{said}");
        let told = pill.telling().unwrap();
        assert!(told.text.starts_with("Voici la diapo 1") && told.state != "paused", "{said} : {}", told.state);
    }
}

/// Pendant la conversation continue : « lance la présentation » l’ouvre et la raconte. Ce qui s’entend devant le récit
/// se juge dans `heard_over.rs`.
#[test]
fn a_tale_asked_in_the_conversation_is_told_and_driven() {
    let mut pill = state_of("rien");
    pill.live_since = Some(Instant::now());
    let id = pill.announce_text("agent:mails", Some("Mails"), "Revue", "Une.\nDeux.").unwrap();
    let mut told = shows(true);
    told.id.clone_from(&id);
    pill.contents.iter_mut().find(|known| known.question.id == id).unwrap().question = told;
    pill.told(super::super::Report { content: Some(id), asked_to_see: true, ..super::super::Report::of("agent:mails", "Revue") });
    assert_eq!(pill.route_aloud("Ok Alfred, lance la présentation", None), Effect::None);
    pill.follow_tale();
    assert!(pill.telling().is_some() && pill.tale_talks(), "ouverte, et elle se raconte");
    assert!(crate::pill::asks::asks_to_start("Ok Alfred, lance la présentation"));
}

#[test]
fn an_order_typed_in_the_thread_of_alfred_is_done_once() {
    let mut pill = state_of("vue");
    let typed = |agent: &str, text: &str| super::super::typed::Typed { conversation: "c2".into(), agent: agent.into(), thread: true, since: 0, text: text.into() };
    assert_eq!(pill.typed_order(&typed("builder", "la suivante"), false), None);
    assert_eq!(pill.typed_order(&typed("alfred", "la suivante"), false), Some(Order::Next));
    assert_eq!(pill.typed_order(&typed("alfred", "lance les tests"), false), None);
    // Rien à l’écran : seulement s’il nomme son objet.
    let mut empty = Pill::default();
    assert_eq!(empty.typed_order(&typed("alfred", "stop"), true), None);
    assert_eq!(empty.typed_order(&typed("alfred", "écoute la réunion"), false), Some(Order::ListenStart));
    assert!(super::super::typed::with_notes_of(&mut pill, "c2").contains("déjà fait"));
}

/// L’outil `screen` : le geste se fait, la réponse dit l’écran ; fermer marche toujours ; sinon le fait et la voie.
#[tokio::test(flavor = "multi_thread")]
async fn the_agent_tool_acts_like_him() {
    let (state, _dir) = test_state();
    let call = |args: Value| {
        let state = state.clone();
        async move { crate::entry::agent_tools::run_tool(&state, "ordres", "screen", &args).await }
    };
    *super::super::pill() = state_of("vue");
    let told = call(json!({ "action": "page", "target": "4" })).await.unwrap();
    assert_eq!(told["shown"]["item"], json!("Point 4 Diapo 4"), "{told}");
    assert_eq!(call(json!({ "action": "show", "target": "Point 7" })).await.unwrap()["shown"]["item"], json!("Point 7 Diapo 7"));
    assert!(call(json!({ "action": "close" })).await.unwrap()["shown"].is_null());
    assert!(call(json!({ "action": "close" })).await.is_ok(), "sans rien devant, fermer réussit");
    let refused = call(json!({ "action": "next" })).await.unwrap_err();
    assert!(refused.message.contains("Rien à tourner"), "{}", refused.message);
    let told = call(json!({ "action": "open" })).await.unwrap();
    assert_eq!(told["shown"]["title"], json!("Bilan de mars"), "{told}");
    assert_eq!(call(json!({ "action": "state" })).await.unwrap()["listening"], Value::Null);
    // Une vidéo devant (AP-179) : la réponse donne la position, la durée et si elle passe.
    let film = questions::parse(&json!({ "question": "Démo", "items": [{ "id": "1", "title": "Démo", "show": { "label": "Démo", "file": "/tmp/essai/demo.mp4" } }] }), "c1", "Mails", 1).unwrap();
    let mut pill = Pill::default();
    pill.enqueue(film.clone()).unwrap();
    pill.show(&film.id, "1").unwrap();
    *super::super::pill() = pill;
    for (args, position, playing) in [
        (json!({ "action": "video_play" }), "0:00", true),
        (json!({ "action": "video_seek", "at": "2:00" }), "2:00", true),
        (json!({ "action": "video_skip", "by": -30 }), "1:30", true),
        (json!({ "action": "video_pause" }), "1:30", false),
    ] {
        let told = call(args.clone()).await.unwrap();
        assert_eq!((&told["video"]["position"], &told["video"]["playing"]), (&json!(position), &json!(playing)), "{args} : {told}");
    }
    assert!(call(json!({ "action": "video_seek", "at": "bientôt" })).await.is_err());
    let tool = crate::pill::orders::tool();
    let typed = |line: &str| crate::entry::agent_cli::parse_args(&tool, &line.split(' ').map(str::to_string).collect::<Vec<_>>(), None, None).unwrap();
    assert_eq!(typed("video_skip --by -30"), json!({ "action": "video_skip", "by": -30 }));
    assert_eq!(typed("video_seek --at 2:00"), json!({ "action": "video_seek", "at": "2:00" }));
    *super::super::pill() = Pill::default();
}
