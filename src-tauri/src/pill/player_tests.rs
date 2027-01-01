
use crate::pill::sound::mirror;
use crate::pill::sound::playing;
use crate::pill::sound::sounding;
use std::path::{Path, PathBuf};
use serde_json::json;
use super::super::orders::Order;
use super::super::{questions, Effect, Phase, Pill};
use super::*;

/// Une diapo (une page HTML qui lie une vidéo), une vidéo, puis une image.
fn deck(say: bool) -> Pill {
    let mut items = vec![
        json!({ "id": "1", "title": "Diapo", "show": { "label": "Diapo", "body": "Voir [la démo](demo.mp4)." } }),
        json!({ "id": "2", "title": "Démo", "show": { "label": "Démo", "file": "/tmp/essai/demo.mp4" } }),
        json!({ "id": "3", "title": "Toit", "show": { "label": "Toit", "image": "/tmp/essai/toit.png" } }),
    ];
    if say {
        items[0]["show"]["say"] = json!(["Voici la première diapo. Elle parle du chantier. Il avance bien."]);
        items[1]["show"]["say"] = json!(["Regardons la démo."]);
    }
    let question = questions::parse(&json!({ "question": "Revue", "items": items }), "c1", "Mails", 1).unwrap();
    let mut pill = Pill::default();
    pill.enqueue(question.clone()).unwrap();
    pill.show(&question.id, "1").unwrap();
    pill.follow_tale();
    pill.follow_media();
    pill
}

fn settle(pill: &mut Pill) {
    pill.follow_tale();
    pill.follow_media();
}

/// La vidéo devant, ouverte par la vue : sa durée est connue.
fn video() -> Pill {
    let mut pill = deck(false);
    let question = pill.preview.clone().unwrap().0;
    pill.show(&question, "2").unwrap();
    settle(&mut pill);
    report(&mut pill, 0.0, 600.0);
    pill
}

/// Ce que la vue rend de son lecteur.
fn report(pill: &mut Pill, position: f64, duration: f64) -> bool {
    let (question, item) = pill.preview.clone().unwrap();
    let serial = pill.media_view().unwrap().serial;
    pill.media_heard(&Heard { question, item, serial, position: Some(position), duration, ..Heard::default() })
}

fn says(pill: &mut Pill, said: &str) -> Effect {
    pill.start_listening();
    settle(pill);
    let effect = pill.route(said);
    settle(pill);
    effect
}

fn wanted(pill: &Pill) -> (bool, Option<f64>) {
    let view = pill.media_view().unwrap();
    (view.playing, view.seek.map(|seek| seek.at))
}

fn front(pill: &Pill) -> String {
    pill.preview.clone().unwrap().1
}

#[test]
fn each_order_drives_the_video() {
    let mut pill = video();
    assert_eq!(wanted(&pill), (false, None), "elle ne part pas seule");
    for (said, expected) in [
        ("lance la vidéo", (true, None)),
        ("pause", (false, None)),
        ("reprends", (true, None)),
        ("va à deux minutes", (true, Some(120.0))),
        ("avance un peu", (true, Some(130.0))),
        ("recule de trente secondes", (true, Some(100.0))),
        ("avance de deux minutes", (true, Some(220.0))),
        ("mets-toi à 2 min 30", (true, Some(150.0))),
        ("remets ce passage", (true, Some(140.0))),
        ("reviens au début", (true, Some(0.0))),
        ("va à la fin", (true, Some(599.0))),
        ("stop", (false, Some(599.0))),
    ] {
        assert!(matches!(says(&mut pill, said), Effect::None), "{said}");
        assert_eq!(wanted(&pill), expected, "{said}");
        assert_eq!(front(&pill), "2", "{said}");
    }
}

#[test]
fn next_and_previous_change_the_content_never_the_position() {
    let mut pill = video();
    says(&mut pill, "suivante");
    assert_eq!(front(&pill), "3");
    says(&mut pill, "précédente");
    assert_eq!(front(&pill), "2");
    // « La deux » est un contenu, « deux minutes » un instant.
    says(&mut pill, "va à la trois");
    assert_eq!(front(&pill), "3");
}

#[test]
fn without_a_video_the_words_keep_their_meaning() {
    let mut pill = deck(false);
    says(&mut pill, "avance");
    assert_eq!(front(&pill), "2", "« avance » tourne");
    says(&mut pill, "avance");
    assert_eq!(front(&pill), "2", "devant la vidéo, il avance la lecture");
    assert_eq!(wanted(&pill).1, Some(10.0));
    let slide = deck(false);
    for said in ["va à deux minutes", "avance de trente secondes", "remets ce passage"] {
        assert!(!slide.takes_order(said, false), "{said}");
    }
    assert!(Pill::default().ordered("va à deux minutes", false).is_none());
}

#[test]
fn an_instant_after_the_end_goes_one_second_before_it_and_says_so() {
    let mut pill = video();
    let effect = says(&mut pill, "va à une heure dix");
    assert!(matches!(&effect, Effect::Order(Order::Notice(said)) if said.contains("10:00")), "{effect:?}");
    assert_eq!(wanted(&pill).1, Some(599.0));
}

#[test]
fn an_older_report_does_not_undo_an_order() {
    let mut pill = video();
    let (question, item) = pill.preview.clone().unwrap();
    let before = pill.media_view().unwrap().serial;
    pill.media_seek(120.0);
    assert!(!pill.media_heard(&Heard { question, item, serial: before, position: Some(3.0), duration: 600.0, playing: Some(true), ..Heard::default() }));
    assert_eq!((pill.player().unwrap().position, pill.media_playing()), (120.0, false));
}

#[test]
fn speaking_holds_the_video_and_a_question_leaves_it_paused() {
    let mut pill = video();
    pill.media_play();
    pill.start_listening();
    settle(&mut pill);
    assert!(!pill.media_playing(), "il parle : pause");
    pill.route("");
    settle(&mut pill);
    assert!(pill.media_playing(), "rien n’en sort : elle repart");
    // Un ordre de lecture : elle repart aussi.
    says(&mut pill, "avance de dix secondes");
    assert!(pill.media_playing());
    // Une vraie question : elle attend « reprends ».
    assert!(matches!(says(&mut pill, "et ça coûte combien au total ?"), Effect::Send { .. }));
    pill.phase = Phase::Closed;
    settle(&mut pill);
    assert!(!pill.media_playing());
    says(&mut pill, "reprends");
    assert!(pill.media_playing());
}

/// Ce seul essai touche le drapeau global : la voix le lit.
#[test]
fn alfred_is_silent_while_it_plays() {
    let mut pill = video();
    pill.media_play();
    assert!(mirror(&pill), "la lecture commence : la voix se coupe");
    assert!(playing() && sounding());
    pill.media_pause();
    assert!(!mirror(&pill));
    assert!(!playing() && sounding(), "sa transcription peut encore arriver");
}

#[test]
fn a_clip_of_a_link_comes_back_to_the_same_slide_and_word() {
    for back in ["reviens à la présentation", "ferme", "échap", "fin"] {
        let mut pill = deck(true);
        let run = pill.telling().map(|told| told.state);
        assert_eq!(run, Some("waiting"));
        let question = pill.preview.clone().unwrap().0;
        let clip = crate::pill::announcing::of_clip("c1", "Mails", Path::new("/tmp/essai/demo.mp4"), Some(120));
        pill.open_clip(clip);
        settle(&mut pill);
        assert_eq!(wanted(&pill), (true, Some(120.0)), "{back}");
        assert!(pill.telling().is_none(), "le récit attend");
        match back {
            "échap" => pill.step_back(),
            "fin" => {
                let (question, item) = pill.preview.clone().unwrap();
                let serial = pill.media_view().unwrap().serial;
                pill.media_heard(&Heard { question, item, serial, position: Some(600.0), duration: 600.0, ended: true, ..Heard::default() });
            }
            said => {
                says(&mut pill, said);
            }
        }
        settle(&mut pill);
        assert_eq!(pill.preview, Some((question, "1".into())), "{back}");
        let told = pill.telling().expect("le récit est revenu");
        assert!(told.text.starts_with("Voici la première diapo") && told.said == 0 && told.state == "waiting", "{back} : {}", told.state);
        assert_eq!(pill.queue.len(), 1, "{back} : la vidéo ne reste pas");
    }
}

#[test]
fn an_unreadable_video_keeps_its_sheet() {
    let mut pill = video();
    let (question, item) = pill.preview.clone().unwrap();
    assert!(pill.media_heard(&Heard { question, item, failed: true, ..Heard::default() }));
    assert!(pill.media_failed() && pill.media_over());
    assert!(pill.preview.is_some(), "jamais d’écran vide");
    for said in ["lance la vidéo", "va à deux minutes", "avance de dix secondes"] {
        assert!(!pill.applies(&Order::SeekTo(1), false) && !pill.takes_order(said, false), "{said}");
    }
}

#[test]
fn the_excerpt_asked_by_the_agent_starts_and_stops_where_it_says() {
    let question = questions::parse(&json!({ "question": "Extrait", "show": [{ "label": "A", "file": "/tmp/a.mp4#t=10,20" }, { "label": "B", "file": "/tmp/b.mp4", "start": "1:30", "end": 100 }] }), "c1", "Mails", 1);
    let question = question.unwrap_or_else(|_| {
        questions::parse(&questions::spread(&json!({ "question": "Extrait", "show": [{ "label": "A", "file": "/tmp/a.mp4#t=10,20" }, { "label": "B", "file": "/tmp/b.mp4", "start": "1:30", "end": 100 }] })), "c1", "Mails", 1).unwrap()
    });
    let times: Vec<_> = question.items.iter().filter_map(|item| item.show.as_ref()).map(|show| (show.start, show.end, show.file.as_ref().unwrap().path.as_str())).collect();
    assert_eq!(times, [(Some(10), Some(20), "/tmp/a.mp4"), (Some(90), Some(100), "/tmp/b.mp4")]);
    let mut pill = Pill::default();
    pill.enqueue(question.clone()).unwrap();
    pill.show(&question.id, &question.front().unwrap()).unwrap();
    pill.follow_media();
    assert_eq!(wanted(&pill), (false, Some(10.0)));
    pill.media_play();
    assert!(report(&mut pill, 20.0, 600.0), "la fin de l’extrait arrête la lecture");
    assert!(!pill.media_playing() && pill.media_over());
}

#[test]
fn a_link_to_a_video_of_the_disk_stays_in_the_view() {
    let folder = Path::new("/tmp/essai/page");
    let found = |href: &str| linked(href, Some(folder));
    assert_eq!(found("demo.mp4"), Some((folder.join("demo.mp4"), None)));
    assert_eq!(found("./v/demo%20finale.webm#t=120"), Some((folder.join("v/demo finale.webm"), Some(120))));
    assert_eq!(found("/tmp/son.mp3#t=1:30"), Some((PathBuf::from("/tmp/son.mp3"), Some(90))));
    #[cfg(unix)]
    assert_eq!(found("file:///tmp/a%20b.mov"), Some((PathBuf::from("/tmp/a b.mov"), None)));
    for outside in ["https://exemple.fr/demo.mp4", "//serveur.exemple.fr/demo.mp4", "javascript:alert(1)", "data:video/mp4;base64,AA", "page.html", "mailto:a@exemple.fr"] {
        assert_eq!(found(outside), None, "{outside}");
    }
    assert_eq!(linked("demo.mp4", None), None, "sans dossier, un chemin relatif ne se devine pas");
    let html = r#"<a href="notes.html">n</a> <a href="v.mp4?x&amp;y">non</a> <a href='demo.mp4#t=2:00'>Démo</a>"#;
    assert_eq!(first_link(html, Some(folder)), Some((folder.join("demo.mp4"), Some(120))));
    assert_eq!(first_link("Voir [la démo](<demo.mp4>).", Some(folder)), Some((folder.join("demo.mp4"), None)));
    assert_eq!(clock(3728.0), "1:02:08");
    assert_eq!(clock(102.4), "1:42");
}

#[test]
fn launching_the_video_of_a_slide_opens_its_link() {
    let mut pill = deck(false);
    assert_eq!(says(&mut pill, "lance la vidéo"), Effect::Order(Order::LinkedVideo));
    assert!(!pill.takes_order("pause", false), "rien à mettre en pause sur la diapo");
}
