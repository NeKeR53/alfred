use std::sync::Arc;
use std::time::Duration;

use chrono::{Local, TimeZone};

use super::apps::{find, Found};
use super::adapters::fake::Fake;
use super::*;
use crate::accounts::clients::testing::test_state;

async fn on(state: &Arc<AppState>, fake: &Arc<Fake>, order: Desk) -> AppResult<Done> {
    make_within(state, fake.clone(), order, Duration::from_secs(5)).await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sound_moves_and_comes_back() {
    let (state, _dir) = test_state();
    let fake = Arc::new(Fake::default());
    let done = on(&state, &fake, Desk::VolumeDown).await.unwrap();
    assert_eq!((done.said.as_str(), done.aloud, done.undo), ("Son à 40 %", false, Some(Desk::Volume(50))));
    assert_eq!(on(&state, &fake, Desk::Volume(95)).await.unwrap().said, "Son à 95 %");
    assert_eq!(on(&state, &fake, Desk::VolumeUp).await.unwrap().said, "Son à 100 %");
    assert_eq!(on(&state, &fake, Desk::Mute).await.unwrap().undo, Some(Desk::Unmute));
    assert_eq!(on(&state, &fake, Desk::Mute).await.unwrap().undo, None, "déjà coupé");
    // Monter un son coupé le remet, et l’inverse le recoupe.
    assert_eq!(on(&state, &fake, Desk::VolumeUp).await.unwrap().undo, Some(Desk::Mute));
    assert!(!fake.sound.lock().unwrap().muted);
}

#[tokio::test(flavor = "multi_thread")]
async fn brightness_media_lock_and_apps() {
    let (state, _dir) = test_state();
    let fake = Arc::new(Fake::default());
    assert_eq!(on(&state, &fake, Desk::BrightnessUp).await.unwrap().undo, Some(Desk::Brightness(60)));
    assert_eq!(on(&state, &fake, Desk::Next).await.unwrap().undo, Some(Desk::Previous));
    on(&state, &fake, Desk::Pause).await.unwrap();
    on(&state, &fake, Desk::Lock).await.unwrap();
    assert_eq!(on(&state, &fake, Desk::Open("safari".into())).await.unwrap().said, "J’ouvre Safari");
    assert_eq!(fake.asked(), ["brightness 70", "Next", "Pause", "lock", "open Safari"]);
    assert!(on(&state, &fake, Desk::Open("microsoft".into())).await.unwrap_err().message.contains("Microsoft Excel, Microsoft Word"));
    assert!(on(&state, &fake, Desk::Open("/etc/passwd".into())).await.unwrap_err().message.contains("Aucune application"));
}

#[test]
fn an_app_is_found_as_it_is_said_or_heard() {
    let fake = Fake::default();
    let found = |said: &str| match find(said, &fake.apps) {
        Found::One(app) => app.name.clone(),
        Found::Several(_) => "plusieurs".into(),
        Found::None => "aucune".into(),
    };
    for (said, name) in [
        ("Safari", "Safari"), ("safarie", "Safari"), ("chrome", "Google Chrome"), ("la calculette", "Calculette"), ("calculette", "Calculette"),
        ("calculator", "Calculette"), ("word", "Microsoft Word"), ("excell", "Microsoft Excel"), ("microsoft", "plusieurs"), ("", "aucune"), ("rapport.pdf", "aucune"),
    ] {
        assert_eq!(found(said), name, "{said}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn timers_and_reminders_are_kept_ring_once_and_cancel() {
    let (state, _dir) = test_state();
    let fake = Arc::new(Fake::default());
    let timer = |seconds, subject: &str| Desk::Alarm { kind: alarms::Kind::Timer, when: slots::When::In(seconds), subject: Some(subject.into()) };
    assert_eq!(on(&state, &fake, timer(600, "les pâtes")).await.unwrap().said, "Minuteur de 10 min");
    let later = on(&state, &fake, timer(3600, "le four")).await.unwrap();
    assert!(on(&state, &fake, Desk::Alarms).await.unwrap().said.contains("les pâtes"));
    assert!(on(&state, &fake, Desk::Cancel(None)).await.unwrap_err().message.contains("Plusieurs"));
    let cancelled = on(&state, &fake, later.undo.unwrap()).await.unwrap();
    assert!(matches!(cancelled.undo, Some(Desk::Alarm { .. })), "{cancelled:?}");
    // Relu dans la base : ce que trouve un Alfred redémarré.
    let now = Local::now().timestamp_millis();
    assert!(alarms::ring_due(&state, fake.as_ref(), now).is_empty(), "pas avant l’heure");
    assert_eq!(alarms::ring_due(&state, fake.as_ref(), now + 601_000), ["Minuteur terminé : les pâtes"]);
    assert!(alarms::ring_due(&state, fake.as_ref(), now + 602_000).is_empty(), "une fois");
    assert_eq!(fake.asked(), ["chime"]);
    assert_eq!(next_due(&state), None);
    on(&state, &fake, timer(60, "thé")).await.unwrap();
    let late = alarms::ring_due(&state, fake.as_ref(), now + 3_600_000);
    assert!(late[0].contains("prévu à"), "{late:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn questions_are_answered_aloud() {
    let (state, _dir) = test_state();
    let fake = Arc::new(Fake::default());
    let done = on(&state, &fake, Desk::Battery).await.unwrap();
    assert_eq!((done.said.as_str(), done.aloud), ("Batterie à 66 %, encore 1 h 54", true));
    let at = Local.with_ymd_and_hms(2026, 12, 28, 9, 12, 0).unwrap();
    assert_eq!(clock::time(at).said, "Il est 9 h 12");
    assert_eq!(clock::date(at).said, "Nous sommes le lundi 28 décembre");
    let mut with = Fake::default();
    with.event = Some(Event { title: "Revue".into(), at: at.timestamp_millis(), location: Some("Salle 2".into()) });
    assert_eq!(agenda::next(&with, at - chrono::Duration::hours(1)).unwrap().said, "Revue, 9 h 12, Salle 2");
    assert!(on(&state, &fake, Desk::NextEvent).await.unwrap().said.contains("Aucun rendez-vous"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_capture_goes_where_the_system_puts_them() {
    let (state, dir) = test_state();
    let mut fake = Fake::default();
    fake.captures = Some(dir.path().to_path_buf());
    let done = on(&state, &Arc::new(fake), Desk::Capture).await.unwrap();
    let path = done.said.strip_prefix("Capture rangée : ").unwrap();
    assert!(std::path::Path::new(path).is_file() && path.starts_with(&*dir.path().to_string_lossy()), "{path}");
}

/// Un système lent ne retient pas l’appelant ; une autorisation refusée se dit.
#[tokio::test(flavor = "multi_thread")]
async fn a_slow_or_refused_system_is_said() {
    let (state, _dir) = test_state();
    let mut slow = Fake::default();
    slow.slow = Duration::from_millis(900);
    let slow = Arc::new(slow);
    let started = std::time::Instant::now();
    let done = make_within(&state, slow.clone(), Desk::Lock, BUDGET).await.unwrap();
    assert!(done.said == "C’est en cours." && started.elapsed() < Duration::from_millis(300), "{done:?} {:?}", started.elapsed());
    let mut refused = Fake::default();
    refused.refused = true;
    assert!(on(&state, &Arc::new(refused), Desk::NextEvent).await.unwrap_err().message.contains("Autorisez"));
}

#[tokio::test(flavor = "multi_thread")]
async fn silence_quiets_the_unasked_and_ends_alone() {
    let _one = crate::voice::elsewhere::tests::ONE.lock().await;
    crate::voice::elsewhere::tests::pretend(false, false);
    let (state, _dir) = test_state();
    let fake = Arc::new(Fake::default());
    let done = on(&state, &fake, Desk::Silence(3600)).await.unwrap();
    assert_eq!(done.undo, Some(Desk::SilenceEnd));
    let (unasked, asked) = (crate::voice::reply::silenced(&state, false).await, crate::voice::reply::silenced(&state, true).await);
    assert!(unasked && !asked && silence::active());
    let until = next_due(&state).unwrap();
    // Un redémarrage le retrouve.
    silence::restore(&state);
    assert_eq!(next_due(&state), Some(until));
    silence::end_due(&state, until);
    assert!(!silence::active() && next_due(&state).is_none());
    on(&state, &fake, Desk::Silence(60)).await.unwrap();
    assert!(matches!(on(&state, &fake, Desk::SilenceEnd).await.unwrap().undo, Some(Desk::Silence(_))));
    assert!(!silence::active());
}

#[test]
fn every_action_is_read_and_spelled_back() {
    for action in ACTIONS {
        let order = Desk::from_action(action, Some("10 min"), Some("Safari")).unwrap_or_else(|_| Desk::from_action(action, Some("40"), None).unwrap());
        let spelled = order.spelled();
        let text = |key: &str| spelled[key].as_str().map(str::to_string);
        let again = Desk::from_action(spelled["action"].as_str().unwrap(), text("value").as_deref(), text("target").as_deref()).unwrap();
        assert_eq!(again, order, "{action}");
    }
}

/// Les phrases de Laya : assez de formes par commande et par langue, un quart jamais appris.
#[test]
fn the_phrases_cover_every_command() {
    let phrases: std::collections::BTreeMap<String, std::collections::BTreeMap<String, Vec<serde_json::Value>>> = serde_json::from_str(include_str!("phrases.json")).unwrap();
    let mut actions: Vec<&str> = ACTIONS.to_vec();
    actions.sort_unstable();
    assert_eq!(phrases.keys().map(String::as_str).collect::<Vec<_>>(), actions);
    let held = |list: &[serde_json::Value]| list.iter().filter(|one| one["cote"] == true).count();
    let mut seen = std::collections::HashMap::new();
    for (action, langs) in &phrases {
        for (lang, least) in [("fr", 60), ("en", 15), ("es", 15), ("de", 15), ("it", 15)] {
            let list = &langs[lang];
            assert!(list.len() >= least && held(list) * 4 >= list.len(), "{action} {lang} : {} dont {}", list.len(), held(list));
            for one in list {
                let said = one["text"].as_str().unwrap().to_string();
                assert_eq!(seen.insert(said.clone(), action.clone()), None, "« {said} » deux fois");
            }
        }
    }
    let traps: Vec<serde_json::Value> = serde_json::from_str(include_str!("pieges.json")).unwrap();
    assert!(traps.len() >= 150 && held(&traps) * 4 >= traps.len(), "{} dont {}", traps.len(), held(&traps));
    for one in &traps {
        let said = one["text"].as_str().unwrap();
        assert!(!seen.contains_key(said), "« {said} » est aussi une commande");
    }
}

/// Lecture seule du vrai ordinateur, à la demande : `cargo test --lib desk::tests::reads -- --ignored --nocapture`.
#[cfg(any(target_os = "macos", windows))]
#[test]
#[ignore = "lit le vrai volume, la batterie et la liste des applications"]
fn reads_the_real_computer() {
    let real = super::adapters::native::Native;
    let timed = |name: &str, work: &dyn Fn() -> String| {
        let started = std::time::Instant::now();
        let found = work();
        eprintln!("{name} : {found} ({:?})", started.elapsed());
    };
    timed("volume", &|| format!("{:?}", real.sound().map_err(|error| AppError::from(error).message)));
    timed("batterie", &|| format!("{:?}", real.battery().map_err(|error| AppError::from(error).message)));
    timed("applications", &|| {
        let apps = real.apps().unwrap();
        let known = ["safari", "calculette", "calculator", "reglages systeme"].map(|said| match find(said, &apps) {
            Found::One(app) => app.name.clone(),
            other => format!("{other:?}"),
        });
        format!("{} trouvées, {known:?}", apps.len())
    });
}
