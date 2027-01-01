use std::sync::Mutex;

use super::*;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::mpsc;

use super::activity::*;
use super::adapters::store;
use super::alfred;
use super::diarize::Diarization;
use super::handle;
use super::chunker::Chunker;
use crate::ai::api::Capability;
use std::path::PathBuf;
use std::time::Instant;
use super::folder::*;
use super::items::Item;
use super::known_voices::*;
use super::library::*;
use super::listening::*;
use super::live::SEGMENT;
use super::minutes::*;
use super::naming::*;
use super::preferences::*;
use super::recording::*;
use super::speakers::*;
use super::stored::*;
use super::transcribing::*;
use super::separating::*;
use super::clips::*;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;
use crate::meetings::api::VOICE_MATCH;
use crate::voice::api::Transcriber;
use super::chunker::Chunk;
use crate::voice::stt::BoxFuture;
use crate::voice::VoiceError;

/// Faux transcripteur : répond « n secondes » après `delay`.
struct Fake {
    delay: Duration,
}

impl Transcriber for Fake {
    fn transcribe(&self, samples: Vec<f32>) -> BoxFuture<'_, Result<String, VoiceError>> {
        Box::pin(async move {
            tokio::time::sleep(self.delay).await;
            Ok(format!("{:.0} secondes de parole", samples.len() as f32 / 16_000.0))
        })
    }
}

fn state() -> (tempfile::TempDir, Arc<AppState>) {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(dir.path()).unwrap();
    (dir, state)
}

/// Une voix connue, pour les essais d’autres modules.
pub(crate) fn remember_voice(state: &AppState, name: &str) {
    let voice = store::Voice { id: name.into(), name: name.into(), embedding: vec![1.0, 0.0], samples: 1, source_meeting: None, source_speaker: None };
    store::save_voice(&db(state).unwrap(), &voice).unwrap();
}

fn tone(seconds: f32) -> Vec<f32> {
    (0..(seconds * 16_000.0) as usize).map(|i| 0.2 * (i as f32 * 0.07).sin()).collect()
}

/// Une réunion enregistrée : son écrit, découpé, transcrit dans l’ordre, segments en base et poussés à la page.
#[tokio::test(flavor = "multi_thread")]
async fn chunks_are_transcribed_in_order_and_pushed_to_the_page() {
    let (_dir, state) = state();
    let id = "20261208-100000-abcdef";
    std::fs::create_dir_all(dir(&state, id)).unwrap();
    store::create(&db(&state).unwrap(), &store::NewMeeting { id, title: "Essai", source: "record", status: "recording", language: "fr", model: "large-v3-turbo" }).unwrap();
    let mut events = state.events.subscribe();
    let mut writer = audio_file::create(&audio_path(&state, id), 1).unwrap();
    let mut chunker = Chunker::new();
    let (sender, receiver) = mpsc::unbounded_channel();
    let task = tokio::spawn(transcribe_chunks(state.clone(), id.to_string(), Ok(Arc::new(Fake { delay: Duration::from_millis(20) })), receiver));
    for part in [tone(5.0), vec![0.0005; 16_000], tone(6.0), vec![0.0005; 32_000]] {
        for sample in &part {
            writer.write_sample(audio_file::to_i16(*sample)).unwrap();
        }
        writer.flush().unwrap();
        for chunk in chunker.push(&part) {
            sender.send(chunk.into()).unwrap();
        }
    }
    if let Some(chunk) = chunker.finish() {
        sender.send(chunk.into()).unwrap();
    }
    writer.finalize().unwrap();
    drop(sender);
    task.await.unwrap();
    let segments = store::segments(&db(&state).unwrap(), id).unwrap();
    assert_eq!(segments.len(), 2, "{segments:?}");
    assert!(segments[0]["text"].as_str().unwrap().contains("secondes de parole"));
    assert!(segments[0]["endMs"].as_i64() <= segments[1]["startMs"].as_i64());
    let mut pushed = 0;
    while let Ok(event) = events.try_recv() {
        if event.name == SEGMENT {
            pushed += 1;
        }
    }
    assert_eq!(pushed, 2);
}

/// Un transcripteur introuvable n’empêche pas la réunion : elle le dit.
#[tokio::test(flavor = "multi_thread")]
async fn a_missing_transcriber_is_told_not_hidden() {
    let (_dir, state) = state();
    let id = "20261208-100000-aaaaaa";
    store::create(&db(&state).unwrap(), &store::NewMeeting { id, title: "Essai", source: "record", status: "recording", language: "fr", model: "large-v3-turbo" }).unwrap();
    let (sender, receiver) = mpsc::unbounded_channel();
    sender.send(Chunk { start: 0, end: 16_000, track: None }.into()).unwrap();
    drop(sender);
    transcribe_chunks(state.clone(), id.into(), Err(AppError::new("Le modèle Whisper large-v3-turbo n’est pas téléchargé.")), receiver).await;
    let meeting = meeting_of(&db(&state).unwrap(), id).unwrap();
    assert!(meeting["notice"].as_str().unwrap().contains("pas téléchargé"), "{meeting}");
}

fn voice(id: &str, name: &str, embedding: Vec<f32>) -> store::Voice {
    store::Voice { id: id.into(), name: name.into(), embedding, samples: 1, source_meeting: None, source_speaker: None }
}

#[test]
fn recorded_voices_are_recognized_once_each_above_the_threshold() {
    let voices = vec![voice("v1", "Marie", vec![1.0, 0.0, 0.0]), voice("v2", "Paul", vec![0.0, 1.0, 0.0])];
    let speakers = vec![vec![0.9, 0.3, 0.0], vec![0.95, 0.1, 0.0], vec![0.1, 0.2, 1.0], vec![0.1, 0.9, 0.1]];
    let names = recognize(&voices, &speakers, VOICE_MATCH, &[]);
    // Les deux premiers ressemblent à Marie : seul le plus proche la reçoit.
    assert_eq!(names[0], None);
    assert_eq!(names[1].as_ref().map(|n| n.1.as_str()), Some("Marie"));
    assert_eq!(names[2], None);
    assert_eq!(names[3].as_ref().map(|n| n.1.as_str()), Some("Paul"));
}

/// Avec les personnes présentes (seuil 0,5), une voix enregistrée ne va encore qu’à un locuteur : l’interlocuteur,
/// proche de la voix d’Alexandre, ne prend pas son nom.
#[test]
fn an_expected_voice_still_goes_to_one_speaker_only() {
    let voices = vec![voice("v1", "Alexandre", vec![1.0, 0.0, 0.0])];
    let speakers = vec![vec![0.95, 0.3, 0.0], vec![0.6, 0.8, 0.0]];
    let names = recognize(&voices, &speakers, EXPECTED_VOICE_MATCH, &[]);
    assert_eq!(names[0].as_ref().map(|n| n.1.as_str()), Some("Alexandre"));
    assert_eq!(names[1], None);
}

fn heir_names(heirs: &[Option<Heir>]) -> Vec<Option<String>> {
    heirs.iter().map(|h| h.as_ref().and_then(|h| h.name.as_ref()).map(|n| n.0.clone())).collect()
}

/// Deux voix au même micro, nommées en direct ; la séparation finale renumérote. Chaque nom va à sa voix, un pour
/// un : l’interlocuteur, à 0,69 du nom d’Alexandre, ne le prend pas (avant : 0,6 suffisait, et deux locuteurs
/// pouvaient hériter du même nom).
#[test]
fn names_follow_their_voices_one_to_one_after_a_new_separation() {
    let named: Vec<store::NamedSpeaker> = vec![("Alexandre".into(), Some("v1".into()), vec![0.9, 0.436, 0.0])];
    // Locuteur 1 : l’interlocuteur ; locuteur 2 : Alexandre (0,9).
    let speakers = vec![vec![0.3, 0.954, 0.0], vec![1.0, 0.0, 0.0]];
    let heirs = inherit_names(&named, &speakers, 2);
    assert_eq!(heir_names(&heirs), vec![None, Some("Alexandre".to_string())]);
    assert!(heirs[0].as_ref().unwrap().how.contains("non repris"), "{heirs:?}");
    // Deux noms, deux voix : chacun le sien, même quand l’un est proche des deux.
    let named: Vec<store::NamedSpeaker> = vec![("Alexandre".into(), None, vec![1.0, 0.0, 0.0]), ("Karim".into(), None, vec![0.3, 0.954, 0.0])];
    let speakers = vec![vec![0.62, 0.785, 0.0], vec![0.98, 0.2, 0.0]];
    assert_eq!(heir_names(&inherit_names(&named, &speakers, 2)), vec![Some("Karim".to_string()), Some("Alexandre".to_string())]);
    // Une même voix scindée en deux locuteurs (0,9 et plus) garde son nom des deux côtés.
    let named: Vec<store::NamedSpeaker> = vec![("Alexandre".into(), None, vec![1.0, 0.0, 0.0])];
    let speakers = vec![vec![0.95, 0.31, 0.0], vec![0.9, 0.0, 0.436]];
    assert_eq!(heir_names(&inherit_names(&named, &speakers, 2)), vec![Some("Alexandre".to_string()), Some("Alexandre".to_string())]);
}

/// Diarisation appliquée, locuteur nommé et mémorisé, reconnu à la réunion suivante, puis oublié.
#[tokio::test(flavor = "multi_thread")]
async fn a_named_voice_is_recognized_in_the_next_meeting_and_can_be_forgotten() {
    let (_dir, state) = state();
    let first = "20261208-100000-111111";
    let second = "20261208-110000-222222";
    for id in [first, second] {
        let db = db(&state).unwrap();
        store::create(&db, &store::NewMeeting { id, title: "Point", source: "import", status: "ready", language: "fr", model: "large-v3-turbo" }).unwrap();
        store::add_segment(&db, id, 0, 4_000, "Bonjour.").unwrap();
        store::add_segment(&db, id, 4_000, 9_000, "Réponse.").unwrap();
    }
    let diarization = |a: Vec<f32>, b: Vec<f32>| Diarization {
        turns: vec![diarize::Turn { start: 0.0, end: 4.0, speaker: 0 }, diarize::Turn { start: 4.2, end: 9.0, speaker: 1 }],
        embeddings: vec![a, b],
        ..Default::default()
    };
    apply_diarization(&state, first, &diarization(vec![1.0, 0.0, 0.1], vec![0.0, 1.0, 0.0]), Names::Fresh, true).unwrap();
    let meeting = get(&state, first).unwrap();
    assert_eq!(meeting["segments"][0]["speaker"], 0);
    assert_eq!(meeting["segments"][1]["speaker"], 1);
    assert_eq!(meeting["speakers"][1]["name"], "Locuteur 2");
    name_speaker(&state, first, 0, "Marie", true).unwrap();
    // Même voix, légèrement différente, et dans l’autre ordre.
    apply_diarization(&state, second, &diarization(vec![0.0, 0.9, 0.2], vec![0.95, 0.05, 0.12]), Names::Fresh, true).unwrap();
    let meeting = get(&state, second).unwrap();
    assert_eq!(meeting["speakers"][1]["name"], "Marie");
    assert_eq!(meeting["speakers"][0]["name"], "Locuteur 1");
    let voices = voices(&state).unwrap();
    assert_eq!(voices.as_array().unwrap().len(), 1);
    // Nommer à nouveau « marie » garde la même voix, et son empreinte devient celle de ce locuteur : le dernier
    // nommage fait foi, sans moyenne.
    name_speaker(&state, second, 1, "marie", true).unwrap();
    let stored = store::voices(&db(&state).unwrap()).unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].samples, 2);
    assert_eq!(stored[0].id, voices[0]["id"].as_str().unwrap());
    assert!(diarize::cluster::cosine(&stored[0].embedding, &[0.95, 0.05, 0.12]) > 0.9999, "{:?}", stored[0].embedding);
    assert_eq!((stored[0].source_meeting.as_deref(), stored[0].source_speaker), (Some(second), Some(1)));
    store::forget_voice(&db(&state).unwrap(), voices[0]["id"].as_str().unwrap()).unwrap();
    // Oubliée, elle n’est plus reconnue : la troisième réunion ne la nomme pas. Le nom dit dans la deuxième y reste.
    let third = "20261208-120000-333333";
    {
        let db = db(&state).unwrap();
        store::create(&db, &store::NewMeeting { id: third, title: "Point", source: "import", status: "ready", language: "fr", model: "large-v3-turbo" }).unwrap();
        store::add_segment(&db, third, 0, 4_000, "Bonjour.").unwrap();
        store::add_segment(&db, third, 4_000, 9_000, "Réponse.").unwrap();
    }
    for (id, name) in [(second, "marie"), (third, "Locuteur 2")] {
        apply_diarization(&state, id, &diarization(vec![0.0, 0.9, 0.2], vec![0.95, 0.05, 0.12]), Names::Fresh, true).unwrap();
        assert_eq!(get(&state, id).unwrap()["speakers"][1]["name"], name);
    }
}

/// Une voix nommée pendant l’enregistrement prend, à la fin, l’empreinte finale de son locuteur (plus sûre que celle
/// du direct). Nommée ensuite dans une réunion plus récente, elle prend celle-là ; relancer la séparation de la
/// première réunion ne l’écrase pas.
#[tokio::test(flavor = "multi_thread")]
async fn the_final_print_replaces_the_live_one_and_an_older_meeting_does_not_overwrite_a_newer_naming() {
    let (_dir, state) = state();
    let older = "20261211-090000-111111";
    let newer = "20261212-090000-222222";
    for id in [older, newer] {
        let db = db(&state).unwrap();
        store::create(&db, &store::NewMeeting { id, title: "Point", source: "record", status: "recording", language: "fr", model: "large-v3-turbo" }).unwrap();
        store::add_segment(&db, id, 0, 5_000, "Bonjour.").unwrap();
        store::add_segment(&db, id, 5_000, 10_000, "Réponse.").unwrap();
        std::fs::create_dir_all(dir(&state, id)).unwrap();
    }
    let turn = |start: f64, end: f64, speaker: usize| diarize::Turn { start, end, speaker };
    let two = |a: Vec<f32>, b: Vec<f32>| Diarization { turns: vec![turn(0.0, 5.0, 0), turn(5.0, 10.0, 1)], embeddings: vec![a, b], ..Default::default() };
    // Les mêmes moments, sous d’autres numéros : la première à parler est le locuteur 2.
    let renumbered = |a: Vec<f32>, b: Vec<f32>| Diarization { turns: vec![turn(0.0, 5.0, 1), turn(5.0, 10.0, 0)], embeddings: vec![a, b], ..Default::default() };
    let stored = || store::voices(&db(&state).unwrap()).unwrap().remove(0);
    // En direct : Marie est nommée sur une empreinte prise tôt.
    let live = vec![0.8, 0.6, 0.0];
    apply_diarization(&state, older, &two(live.clone(), vec![0.0, 0.0, 1.0]), Names::KeepNumbers, false).unwrap();
    name_speaker(&state, older, 0, "Marie", true).unwrap();
    assert!(diarize::cluster::cosine(&stored().embedding, &live) > 0.9999);
    // Séparation finale, renumérotée : Marie est le locuteur 2, avec une empreinte sur tout le son.
    let last = vec![0.95, 0.31, 0.0];
    apply_diarization(&state, older, &renumbered(vec![0.0, 0.0, 1.0], last.clone()), Names::Inherit, true).unwrap();
    let voice = stored();
    assert!(diarize::cluster::cosine(&voice.embedding, &last) > 0.9999, "{:?}", voice.embedding);
    assert_eq!((voice.source_meeting.as_deref(), voice.source_speaker, voice.samples), (Some(older), Some(1), 1));
    let log = std::fs::read_to_string(dir(&state, older).join("separation.log")).unwrap();
    assert!(log.contains("Empreinte de « Marie » remplacée (empreinte finale du locuteur 2)"), "{log}");
    // Nommée de nouveau dans une réunion plus récente : cette empreinte fait foi.
    let recent = vec![1.0, 0.0, 0.05];
    apply_diarization(&state, newer, &two(recent.clone(), vec![0.0, 0.0, 1.0]), Names::Fresh, true).unwrap();
    name_speaker(&state, newer, 0, "Marie", true).unwrap();
    assert_eq!(stored().source_meeting.as_deref(), Some(newer));
    // Relancer la vieille réunion garde le nom de Marie, mais pas son empreinte d’alors.
    apply_diarization(&state, older, &renumbered(vec![0.0, 0.0, 1.0], vec![0.9, 0.43, 0.0]), Names::Inherit, true).unwrap();
    assert_eq!(get(&state, older).unwrap()["speakers"][1]["name"], "Marie");
    let voice = stored();
    assert!(diarize::cluster::cosine(&voice.embedding, &recent) > 0.9999, "{:?}", voice.embedding);
    assert_eq!((voice.source_meeting.as_deref(), voice.source_speaker, voice.samples), (Some(newer), Some(0), 2));
}

/// Pendant l’enregistrement : une voix nommée garde son nom aux passes suivantes, une voix déjà enregistrée est
/// reconnue dès qu’elle parle, et la réunion n’est marquée « voix séparées » qu’à la fin.
#[tokio::test(flavor = "multi_thread")]
async fn a_voice_named_during_the_recording_keeps_its_name_and_a_known_voice_is_recognized() {
    let (_dir, state) = state();
    let earlier = "20261210-090000-111111";
    let id = "20261210-100000-222222";
    {
        let db = db(&state).unwrap();
        store::create(&db, &store::NewMeeting { id: earlier, title: "Avant", source: "import", status: "ready", language: "fr", model: "large-v3-turbo" }).unwrap();
        store::add_segment(&db, earlier, 0, 4_000, "Bonjour.").unwrap();
        store::create(&db, &store::NewMeeting { id, title: "En direct", source: "record", status: "recording", language: "fr", model: "large-v3-turbo" }).unwrap();
        store::add_segment(&db, id, 0, 5_000, "On commence ?").unwrap();
        store::add_segment(&db, id, 5_000, 10_000, "Oui, allons-y.").unwrap();
    }
    let turn = |start: f64, end: f64, speaker: usize| diarize::Turn { start, end, speaker };
    // Marie est connue d’une réunion précédente.
    let marie = vec![0.0, 0.0, 1.0];
    apply_diarization(&state, earlier, &Diarization { turns: vec![turn(0.0, 4.0, 0)], embeddings: vec![marie.clone()], ..Default::default() }, Names::Fresh, true).unwrap();
    name_speaker(&state, earlier, 0, "Marie", true).unwrap();
    // Première passe : deux voix inconnues.
    let first = Diarization { turns: vec![turn(0.0, 5.0, 0), turn(5.0, 10.0, 1)], embeddings: vec![vec![1.0, 0.0, 0.0], vec![0.0, 1.0, 0.0]], ..Default::default() };
    apply_diarization(&state, id, &first, Names::KeepNumbers, false).unwrap();
    let meeting = get(&state, id).unwrap();
    assert_eq!(meeting["speakers"][0]["named"], false);
    assert_eq!(meeting["diarized"], false);
    name_speaker(&state, id, 1, "Paul", true).unwrap();
    // Deuxième passe : Marie arrive ; l’empreinte de Paul a un peu bougé, son nom reste.
    db(&state).unwrap().execute("INSERT INTO meeting_segments (meeting, idx, start_ms, end_ms, text) VALUES (?1, 2, 10000, 15000, 'Bonjour à tous.')", [id]).unwrap();
    let second = Diarization {
        turns: vec![turn(0.0, 5.0, 0), turn(5.0, 10.0, 1), turn(10.0, 15.0, 2)],
        embeddings: vec![vec![1.0, 0.0, 0.0], vec![0.1, 0.95, 0.0], vec![0.05, 0.0, 0.98]],
        ..Default::default()
    };
    apply_diarization(&state, id, &second, Names::KeepNumbers, false).unwrap();
    let meeting = get(&state, id).unwrap();
    assert_eq!(meeting["speakers"][1]["name"], "Paul");
    assert_eq!(meeting["speakers"][2]["name"], "Marie");
    assert_eq!(meeting["speakers"][0]["named"], false);
    assert_eq!(meeting["segments"][2]["speaker"], 2);
    // Fin : mêmes numéros, noms gardés, réunion séparée.
    apply_diarization(&state, id, &second, Names::KeepNumbers, true).unwrap();
    let meeting = get(&state, id).unwrap();
    assert_eq!((meeting["speakers"][1]["name"].as_str(), meeting["speakers"][2]["name"].as_str()), (Some("Paul"), Some("Marie")));
    assert_eq!(meeting["diarized"], true);
}

/// Fin de l’enregistrement : la séparation complète regroupe à neuf et renumérote. Un nom donné en direct retrouve sa
/// voix par l’empreinte, et une voix scindée en deux reste une seule personne.
#[tokio::test(flavor = "multi_thread")]
async fn a_name_given_live_follows_its_voice_after_the_final_regrouping() {
    let (_dir, state) = state();
    let id = "20261210-110000-333333";
    {
        let db = db(&state).unwrap();
        store::create(&db, &store::NewMeeting { id, title: "Visio", source: "record", status: "recording", language: "fr", model: "large-v3-turbo" }).unwrap();
        store::add_segment(&db, id, 0, 5_000, "Bonjour.").unwrap();
        store::add_segment(&db, id, 5_000, 10_000, "Salut.").unwrap();
        store::add_segment(&db, id, 10_000, 15_000, "On y va.").unwrap();
    }
    std::fs::create_dir_all(dir(&state, id)).unwrap();
    let turn = |start: f64, end: f64, speaker: usize| diarize::Turn { start, end, speaker };
    let (paul, lea) = (vec![1.0, 0.0, 0.0], vec![0.0, 1.0, 0.0]);
    // En direct : Léa est le locuteur 1, Paul le 2 ; l’utilisateur nomme Paul.
    let live = Diarization { turns: vec![turn(0.0, 5.0, 1), turn(5.0, 10.0, 0)], embeddings: vec![lea.clone(), paul.clone()], ..Default::default() };
    apply_diarization(&state, id, &live, Names::KeepNumbers, false).unwrap();
    name_speaker(&state, id, 1, "Paul", false).unwrap();
    // Séparation finale : Paul parle en premier et sa voix est scindée en deux locuteurs ; Léa est le troisième.
    let last = Diarization {
        turns: vec![turn(0.0, 5.0, 0), turn(5.0, 10.0, 2), turn(10.0, 15.0, 1)],
        embeddings: vec![vec![0.95, 0.1, 0.0], vec![0.9, 0.0, 0.3], vec![0.05, 0.98, 0.0]],
        ..Default::default()
    };
    apply_diarization(&state, id, &last, Names::Inherit, true).unwrap();
    let meeting = get(&state, id).unwrap();
    let names: Vec<&str> = meeting["speakers"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
    // La voix scindée de Paul reste une seule personne, avec tous ses passages.
    assert_eq!(names, vec!["Paul", "Locuteur 3"]);
    assert_eq!((meeting["segments"][0]["speaker"].as_i64(), meeting["segments"][2]["speaker"].as_i64()), (Some(0), Some(0)));
    assert_eq!(meeting["diarized"], true);
    // La séparation est écrite dans le journal de la réunion.
    let log = std::fs::read_to_string(dir(&state, id).join("separation.log")).unwrap();
    assert!(log.contains("nom repris « Paul »"), "{log}");
}

/// Un locuteur sans temps de parole et sans nom n’a pas de ligne : pas de voix fantôme à nommer. Un locuteur nommé
/// garde la sienne, même muet pendant cette passe.
#[tokio::test(flavor = "multi_thread")]
async fn a_speaker_without_speech_or_name_is_not_listed() {
    let (_dir, state) = state();
    let id = "20261210-120000-444444";
    {
        let db = db(&state).unwrap();
        store::create(&db, &store::NewMeeting { id, title: "Point", source: "record", status: "recording", language: "fr", model: "large-v3-turbo" }).unwrap();
        store::add_segment(&db, id, 0, 5_000, "Bonjour.").unwrap();
    }
    let turn = |start: f64, end: f64, speaker: usize| diarize::Turn { start, end, speaker };
    let voices = vec![vec![1.0, 0.0, 0.0], vec![0.0, 1.0, 0.0], vec![0.0, 0.0, 1.0]];
    let first = Diarization { turns: vec![turn(0.0, 3.0, 0), turn(3.0, 5.0, 1)], embeddings: voices.clone(), ..Default::default() };
    apply_diarization(&state, id, &first, Names::KeepNumbers, false).unwrap();
    let speakers = store::speakers(&db(&state).unwrap(), id).unwrap();
    assert_eq!(speakers.iter().map(|s| s["speaker"].as_i64().unwrap()).collect::<Vec<_>>(), vec![0, 1]);
    name_speaker(&state, id, 1, "Marie", false).unwrap();
    let second = Diarization { turns: vec![turn(0.0, 5.0, 0)], embeddings: voices, ..Default::default() };
    apply_diarization(&state, id, &second, Names::KeepNumbers, false).unwrap();
    let speakers = store::speakers(&db(&state).unwrap(), id).unwrap();
    assert_eq!(speakers.len(), 2);
    assert_eq!(speakers[1]["name"], "Marie");
    assert_eq!(speakers[1]["speechMs"], 0);
}

/// Le nombre de participants se donne au départ ou ensuite, de 1 à 20, et s’oublie par `null`.
#[tokio::test(flavor = "multi_thread")]
async fn the_number_of_participants_is_kept_and_checked() {
    let (_dir, state) = state();
    let id = "20261210-130000-555555";
    store::create(&db(&state).unwrap(), &store::NewMeeting { id, title: "Point", source: "record", status: "recording", language: "fr", model: "large-v3-turbo" }).unwrap();
    assert_eq!(get(&state, id).unwrap()["participants"], Value::Null);
    let set = |count: Value| {
        let state = state.clone();
        async move { handle(&state, "meetings.participants.set", &json!({ "id": id, "count": count })).await }
    };
    assert_eq!(set(json!(5)).await.unwrap().unwrap()["participants"], 5);
    assert_eq!(known_participants(&db(&state).unwrap(), id).unwrap(), Some(5));
    assert!(set(json!(0)).await.unwrap().is_err());
    assert!(set(json!(21)).await.unwrap().is_err());
    assert_eq!(known_participants(&db(&state).unwrap(), id).unwrap(), Some(5));
    assert_eq!(set(Value::Null).await.unwrap().unwrap()["participants"], Value::Null);
    // La migration se rejoue sans rien casser.
    store::migrate(&db(&state).unwrap()).unwrap();
}

/// Personnes présentes données : seules leurs voix sont reconnues, avec un seuil plus bas ; une voix absente n’est
/// jamais proposée, même identique. Rien de dit : toutes les voix, seuil habituel.
#[tokio::test(flavor = "multi_thread")]
async fn only_the_people_present_are_recognized_with_a_lower_threshold() {
    let (_dir, state) = state();
    let id = "20261210-140000-666666";
    {
        let db = db(&state).unwrap();
        store::save_voice(&db, &voice("marie", "Marie", vec![1.0, 0.0, 0.0])).unwrap();
        store::save_voice(&db, &voice("paul", "Paul", vec![0.0, 1.0, 0.0])).unwrap();
        store::create(&db, &store::NewMeeting { id, title: "Point", source: "import", status: "recording", language: "fr", model: "large-v3-turbo" }).unwrap();
        store::add_segment(&db, id, 0, 4_000, "Bonjour.").unwrap();
        store::add_segment(&db, id, 4_000, 9_000, "Réponse.").unwrap();
    }
    // Locuteur 1 : à 0,55 de Marie (sous VOICE_MATCH, au-dessus d’EXPECTED_VOICE_MATCH) ; locuteur 2 : Paul tout juste.
    let marie_far = vec![0.55, 0.0, (1.0f32 - 0.55 * 0.55).sqrt()];
    assert!((diarize::cluster::cosine(&marie_far, &[1.0, 0.0, 0.0]) - 0.55).abs() < 1e-3);
    let diarization = Diarization {
        turns: vec![diarize::Turn { start: 0.0, end: 4.0, speaker: 0 }, diarize::Turn { start: 4.2, end: 9.0, speaker: 1 }],
        embeddings: vec![marie_far, vec![0.0, 1.0, 0.0]],
        ..Default::default()
    };
    let names = |state: &AppState| -> Vec<String> {
        get(state, id).unwrap()["speakers"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap().to_string()).collect()
    };
    apply_diarization(&state, id, &diarization, Names::Fresh, true).unwrap();
    assert_eq!(names(&state), vec!["Locuteur 1", "Paul"]);
    let set = |people: Value| {
        let state = state.clone();
        async move { handle(&state, "meetings.people.set", &json!({ "id": id, "people": people })).await.unwrap() }
    };
    assert_eq!(set(json!(["marie", "marie"])).await.unwrap()["people"], json!(["marie"]));
    apply_diarization(&state, id, &diarization, Names::Fresh, true).unwrap();
    assert_eq!(names(&state), vec!["Marie", "Locuteur 2"]);
    assert!(set(json!(["inconnu"])).await.is_err());
    assert_eq!(known_people(&db(&state).unwrap(), id).unwrap(), vec!["marie".to_string()]);
    assert_eq!(set(Value::Null).await.unwrap()["people"], json!([]));
}

#[test]
fn the_export_carries_summary_actions_and_named_transcript() {
    let meeting = json!({
        "title": "Comité", "createdAt": "2026-12-08T10:00:00Z", "durationMs": 3_725_000,
        "speakers": [{ "speaker": 0, "name": "Marie" }],
        "summary": { "summary": "On a parlé budget.", "decisions": ["Budget validé"], "actions": [{ "owner": "Paul", "task": "Envoyer le tableau", "due": "vendredi" }] },
        "segments": [{ "startMs": 65_000, "text": "Le budget est validé.", "speaker": 0 }, { "startMs": 70_000, "text": "Bien.", "speaker": null }],
    });
    let blocks = export_blocks(&meeting);
    let text = markdown("Comité", &blocks);
    assert!(text.contains("durée 1:02:05"), "{text}");
    assert!(text.contains("Participants : Marie"));
    assert!(text.contains("- Budget validé"));
    assert!(text.contains("| Paul | Envoyer le tableau | vendredi |"));
    assert!(text.contains("[01:05] Marie : Le budget est validé."));
    assert!(text.contains("[01:10] Bien."));
    let docx = crate::documents::office::render_docx(Some("Comité"), &blocks).unwrap();
    assert!(crate::documents::docx_text(&docx).unwrap().contains("Envoyer le tableau"));
    assert!(!crate::documents::render_pdf(Some("Comité"), &blocks).is_empty());
    assert!(check_summary(&meeting["summary"]).is_ok());
    assert!(check_summary(&json!({ "summary": "x" })).is_err());
    assert_eq!(transcript_text(&meeting).lines().count(), 2);
}

/// Le SDK des pages et des fonctions passe par `frame.meetings.<méthode>` : la méthode arrive sans son espace de
/// noms (une seule fois « meetings. »), et la liste est rendue une fois l’accord donné.
#[tokio::test(flavor = "multi_thread")]
async fn the_sdk_reaches_meetings_without_doubling_the_namespace() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let subject = crate::accounts::clients::testing::page_subject("reunions");
    {
        let space = state.space().unwrap().root.to_string_lossy().to_string();
        let db = state.app_db.lock().unwrap();
        crate::kernel::app_db::grant(&db, &space, &subject.key(), "meetings:read").unwrap();
    }
    let args = json!({ "subject": subject });
    let listed = handle(&state, "frame.meetings.list", &args).await.expect("commande reconnue");
    assert_eq!(listed.unwrap(), json!([]));
    let recording = handle(&state, "frame.meetings.recording", &args).await.expect("commande reconnue");
    assert!(recording.is_ok(), "{recording:?}");
    let unknown = handle(&state, "frame.meetings.inconnue", &args).await.expect("commande reconnue");
    assert_eq!(unknown.unwrap_err().to_string(), "Méthode inconnue : meetings.inconnue");
}

/// L’arrêt d’un enregistrement : le fil de l’enregistreur (un fil ordinaire, hors de Tokio) lance la suite sans
/// paniquer, et la réunion finit prête. Avant, `tokio::spawn` paniquait sur ce fil et fermait Alfred.
#[tokio::test(flavor = "multi_thread")]
async fn the_end_of_a_recording_runs_from_a_plain_thread() {
    let (_dir, state) = state();
    let id = "20261210-035210-abcdef";
    std::fs::create_dir_all(dir(&state, id)).unwrap();
    store::create(&db(&state).unwrap(), &store::NewMeeting { id, title: "Essai", source: "record", status: "recording", language: "fr", model: "large-v3-turbo" }).unwrap();
    let transcription = tokio::spawn(async {});
    let runtime = tokio::runtime::Handle::current();
    let thread_state = state.clone();
    let next = std::thread::spawn(move || after_recording(&runtime, thread_state, id.to_string(), Ok(()), transcription, None))
        .join()
        .expect("le fil de l’enregistreur ne panique pas");
    next.await.unwrap();
    assert_eq!(meeting_of(&db(&state).unwrap(), id).unwrap()["status"], "ready");
}

/// Un enregistrement de `seconds` de son déjà capté, sur des flux de test ; un seul à la fois, comme le vrai.
async fn recorded(
    state: &Arc<AppState>,
    seconds: f32,
    system: Result<capture::Queue, String>,
    transcriber: impl std::future::Future<Output = AppResult<Arc<dyn Transcriber>>> + Send + 'static,
) -> (Value, Duration, Value) {
    let _one = ONE_RECORDING.lock().await;
    let mic = capture::Queue::default();
    mic.lock().unwrap().extend(tone(seconds));
    let (ready, answer) = std::sync::mpsc::channel();
    ready.send(system.map_err(|error| error.as_str().into())).unwrap();
    let new = NewRecording { kind: Kind::Meeting, id: new_id(), title: "Essai".into(), model: "large-v3-turbo".into(), participants: None, people: Vec::new(), titled: false };
    let asked = Instant::now();
    let started = record_opened(state, "fr", new, capture::Opened::fake(mic, answer), transcriber, async { false }).await.unwrap();
    let took = asked.elapsed();
    tokio::time::sleep(Duration::from_millis(300)).await;
    stop_recording(state).unwrap();
    let id = started["id"].as_str().unwrap().to_string();
    for _ in 0..500 {
        if meeting_of(&db(state).unwrap(), &id).unwrap()["status"] == "ready" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let done = meeting_of(&db(state).unwrap(), &id).unwrap();
    (started, took, done)
}

/// Le vrai démarrage, micro d’essai compris : il prenait le verrou de la base, puis le reprenait en lisant les réglages.
/// Le fil s’attendait lui-même, le micro ne s’ouvrait jamais et plus rien ne lisait la base : Alfred restait muet.
#[tokio::test(flavor = "multi_thread")]
async fn starting_a_recording_does_not_freeze_the_database() {
    let _one = ONE_RECORDING.lock().await;
    let (_dir, state) = state();
    let mic = capture::Queue::default();
    mic.lock().unwrap().extend(tone(1.0));
    let (ready, answer) = std::sync::mpsc::channel();
    ready.send(Err("aucune sortie son".into())).unwrap();
    let open = move |_| Ok(capture::Opened::fake(mic, answer));
    let start = start_recording(&state, Some("Vrai démarrage".into()), None, Vec::new(), open);
    let started = tokio::time::timeout(Duration::from_secs(5), start).await.expect("le démarrage répond").unwrap();
    assert_eq!(started["status"], "recording", "{started}");
    assert_eq!(started["title"], "Vrai démarrage");
    stop_recording(&state).unwrap();
    for _ in 0..250 {
        if activity().recording.is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(activity().recording.is_none(), "une autre écoute peut repartir");
}

/// Une réunion d’un bout à l’autre par les vraies commandes : enregistrer, arrêter, lire, résumer, corriger, exporter,
/// importer, supprimer, puis enregistrer de nouveau. Aucune ne se fige ni ne s’interrompt. Un refus motivé (aucune voix
/// connue) est une réponse ; un fil qui reprend le verrou de la base n’en est pas une (`held.rs`).
#[tokio::test(flavor = "multi_thread")]
async fn every_meeting_command_answers_after_a_real_recording() {
    async fn ask(state: &Arc<AppState>, command: &str, args: Value) -> AppResult<Value> {
        let answer = tokio::time::timeout(Duration::from_secs(10), handle(state, command, &args)).await;
        let answer = answer.unwrap_or_else(|_| panic!("{command} ne répond pas")).unwrap_or_else(|| panic!("{command} inconnue"));
        if let Err(error) = &answer {
            assert_ne!(error.message, "Réunions indisponibles.", "{command} s’est interrompue");
        }
        answer
    }
    async fn record(state: &Arc<AppState>) -> String {
        let mic = capture::Queue::default();
        mic.lock().unwrap().extend(tone(2.0));
        let (ready, answer) = std::sync::mpsc::channel();
        ready.send(Err("aucune sortie son".into())).unwrap();
        let open = move |_| Ok(capture::Opened::fake(mic, answer));
        let start = start_recording(state, None, Some(2), Vec::new(), open);
        let started = tokio::time::timeout(Duration::from_secs(5), start).await.expect("le démarrage répond").unwrap();
        started["id"].as_str().unwrap().to_string()
    }
    async fn settled(state: &Arc<AppState>, id: &str) {
        for _ in 0..500 {
            let free = activity().recording.is_none() && !activity().busy.contains_key(id);
            if free && ask(state, "meetings.get", json!({ "id": id })).await.unwrap()["status"] == "ready" {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("la réunion ne se termine pas");
    }
    async fn stop(state: &Arc<AppState>, id: &str) {
        ask(state, "meetings.record.stop", json!({})).await.unwrap();
        settled(state, id).await;
    }

    let _one = ONE_RECORDING.lock().await;
    let (folder, state) = state();
    let id = record(&state).await;
    assert_eq!(ask(&state, "meetings.recording", json!({})).await.unwrap(), id.as_str());
    assert!(ask(&state, "meetings.delete", json!({ "id": id })).await.unwrap_err().message.contains("Arrêtez"));
    stop(&state, &id).await;
    store::add_segment(&db(&state).unwrap(), &id, 0, 2_000, "Bonjour à tous").unwrap();

    let summary = json!({ "summary": "Point rapide", "decisions": ["Livrer"], "actions": [{ "owner": "Ana", "task": "Écrire", "due": null }] });
    let export = folder.path().join("compte-rendu.md");
    for (command, args) in [
        ("meetings.list", json!({})),
        ("meetings.transcript", json!({ "id": id })),
        ("meetings.search", json!({ "text": "bonjour" })),
        ("meetings.models", json!({})),
        ("meetings.summary.set", json!({ "id": id, "summary": summary })),
        ("meetings.rename", json!({ "id": id, "title": "Point" })),
        ("meetings.participants.set", json!({ "id": id, "count": 3 })),
        ("meetings.people.set", json!({ "id": id, "people": [] })),
        ("meetings.audio", json!({ "id": id, "startMs": 0, "endMs": 1_000 })),
        ("meetings.voices.list", json!({})),
        ("meetings.export", json!({ "id": id, "format": "md", "path": export })),
    ] {
        ask(&state, command, args).await.unwrap_or_else(|error| panic!("{command} : {}", error.message));
    }
    for (command, args) in [
        ("meetings.speaker.rename", json!({ "id": id, "speaker": 0, "name": "Ana" })),
        ("meetings.voice.sample", json!({ "id": id, "speaker": 0 })),
        ("meetings.voices.rename", json!({ "voice": "absente", "name": "Ana" })),
        ("meetings.voices.sample", json!({ "voice": "absente" })),
        ("meetings.voices.forget", json!({ "voice": "absente" })),
    ] {
        let _ = ask(&state, command, args).await;
    }
    assert_eq!(ask(&state, "meetings.get", json!({ "id": id })).await.unwrap()["summary"]["summary"], "Point rapide");

    // Changer les participants a relancé la séparation des voix.
    settled(&state, &id).await;
    // Le son de l’essai ne va pas dans la corbeille du poste.
    std::fs::remove_dir_all(dir(&state, &id)).unwrap();
    ask(&state, "meetings.delete", json!({ "id": id })).await.unwrap();
    assert_eq!(ask(&state, "meetings.list", json!({})).await.unwrap().as_array().unwrap().len(), 0);
    let again = record(&state).await;
    stop(&state, &again).await;
}

/// Le transcripteur met du temps à se préparer : l’enregistrement répond et écrit sans l’attendre, et le début du son
/// est gardé puis transcrit.
#[tokio::test(flavor = "multi_thread")]
async fn a_slow_transcriber_does_not_delay_the_recording_nor_lose_its_beginning() {
    let (_dir, state) = state();
    let slow = async {
        tokio::time::sleep(Duration::from_secs(3)).await;
        Ok(Arc::new(Fake { delay: Duration::ZERO }) as Arc<dyn Transcriber>)
    };
    let (started, took, done) = recorded(&state, 4.0, Ok(capture::Queue::default()), slow).await;
    assert_eq!(started["status"], "recording", "{started}");
    assert!(took < Duration::from_millis(2_500), "réponse en {took:?}");
    assert_eq!(done["status"], "ready", "{done}");
    assert_eq!(done["durationMs"], 4_000, "tout le son capté est écrit");
    let segments = store::segments(&db(&state).unwrap(), done["id"].as_str().unwrap()).unwrap();
    assert!(segments[0]["startMs"].as_i64().unwrap() < 500, "le début est transcrit : {segments:?}");
}

/// Modèle absent et son du système en panne : le micro enregistre quand même, et la réponse dit les deux causes avec
/// le geste à faire.
#[tokio::test(flavor = "multi_thread")]
async fn a_missing_model_or_system_sound_is_told_with_the_answer_while_the_microphone_records() {
    let (_dir, state) = state();
    let cause = crate::voice::missing_model_message("Whisper");
    let missing = async move { Err(AppError::new(cause)) };
    let (started, took, done) = recorded(&state, 2.0, Err("aucune sortie son".into()), missing).await;
    assert!(took < Duration::from_secs(1), "réponse en {took:?}");
    let notice = started["notice"].as_str().unwrap();
    assert!(notice.contains("Transcription impossible") && notice.contains("Réglages › Modèles"), "{notice}");
    assert!(notice.contains("aucune sortie son") && notice.contains(capture::system_help()), "{notice}");
    assert_eq!(done["durationMs"], 2_000, "{done}");
}

/// Le casque se débranche en réunion : le son du système continue de s’écrire, l’utilisateur l’apprend, et le micro
/// rouvert reprend. Avant, plus rien n’était écrit ni animé, sans un mot.
#[tokio::test(flavor = "multi_thread")]
async fn a_lost_microphone_is_told_and_reopened_while_the_system_sound_goes_on() {
    let (_dir, state) = state();
    let (mic, system, back) = (capture::Queue::default(), capture::Queue::default(), capture::Queue::default());
    mic.lock().unwrap().extend(tone(0.5));
    let (ready, answer) = std::sync::mpsc::channel();
    ready.send(Ok(system.clone())).unwrap();
    let mut opened = capture::Opened::fake(mic, answer);
    opened.next_mic = Some(back.clone());
    let id = "20261221-100000-aaaaaa";
    std::fs::create_dir_all(dir(&state, id)).unwrap();
    store::create(&db(&state).unwrap(), &store::NewMeeting { id, title: "Casque", source: "record", status: "recording", language: "fr", model: "large-v3-turbo" }).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let recorder = {
        let (state, stop) = (state.clone(), stop.clone());
        std::thread::spawn(move || {
            let (sender, _receiver) = mpsc::unbounded_channel();
            let (settled, _known) = tokio::sync::oneshot::channel();
            record(&state, id, opened, cutter::Cutter::default(), &stop, &sender, &alfred::Control::default(), settled)
        })
    };
    tokio::time::sleep(MIC_LOST - Duration::from_secs(1)).await;
    let notice = || meeting_of(&db(&state).unwrap(), id).unwrap()["notice"].as_str().unwrap_or_default().to_string();
    assert_eq!(notice(), "", "un court silence n’est pas une panne");
    system.lock().unwrap().extend(tone(1.0));
    tokio::time::sleep(Duration::from_millis(1_800)).await;
    assert!(notice().contains("Le micro a cessé") && notice().contains(capture::mic_help()), "{}", notice());
    // Rouvert : ce qu’il donne s’écrit de nouveau.
    back.lock().unwrap().extend(tone(2.0));
    tokio::time::sleep(Duration::from_millis(400)).await;
    stop.store(true, Ordering::SeqCst);
    recorder.join().unwrap().unwrap();
    let written = meeting_of(&db(&state).unwrap(), id).unwrap()["durationMs"].as_i64().unwrap();
    assert!(written >= 3_400, "micro, son du système, puis micro rouvert : {written} ms");
}

/// Faux transcripteur qui échoue toujours.
struct Broken;

impl Transcriber for Broken {
    fn transcribe(&self, _samples: Vec<f32>) -> BoxFuture<'_, Result<String, VoiceError>> {
        Box::pin(async { Err(VoiceError::Transcription("moteur tombé".into())) })
    }
}

/// Une réunion de 30 s, en trois passages : 0–4 s, 4–24 s (deux voix), 24–30 s.
fn meeting_with_a_long_passage(state: &Arc<AppState>, id: &str) {
    std::fs::create_dir_all(dir(state, id)).unwrap();
    let mut writer = audio_file::create(&audio_path(state, id), 1).unwrap();
    for sample in tone(30.0) {
        writer.write_sample(audio_file::to_i16(sample)).unwrap();
    }
    writer.finalize().unwrap();
    let db = db(state).unwrap();
    store::create(&db, &store::NewMeeting { id, title: "Point", source: "record", status: "diarizing", language: "fr", model: "large-v3-turbo" }).unwrap();
    store::add_segment(&db, id, 0, 4_000, "Bonjour.").unwrap();
    store::add_segment(&db, id, 4_000, 24_000, "Un long passage où deux voix parlent.").unwrap();
    store::add_segment(&db, id, 24_000, 30_000, "Au revoir.").unwrap();
}

fn diarization_with(turns: Vec<(f64, f64, usize)>) -> Diarization {
    Diarization {
        turns: turns.into_iter().map(|(start, end, speaker)| diarize::Turn { start, end, speaker }).collect(),
        embeddings: vec![vec![1.0, 0.0], vec![0.0, 1.0]],
        ..Default::default()
    }
}

fn fake() -> std::future::Ready<AppResult<Arc<dyn Transcriber>>> {
    std::future::ready(Ok(Arc::new(Fake { delay: Duration::from_millis(1) }) as Arc<dyn Transcriber>))
}

/// `(numéro, début, fin, locuteur)` de chaque passage.
fn passages(state: &AppState, id: &str) -> Vec<(i64, i64, i64, Option<i64>)> {
    store::segments(&db(state).unwrap(), id)
        .unwrap()
        .iter()
        .map(|s| (s["idx"].as_i64().unwrap(), s["startMs"].as_i64().unwrap(), s["endMs"].as_i64().unwrap(), s["speaker"].as_i64()))
        .collect()
}

/// Une réplique de 5 s au milieu d’un passage de 20 s : le passage devient trois passages, chacun avec sa voix et son
/// texte retranscrit, aux numéros uniques et dans l’ordre. Refaire la séparation ne change plus rien.
#[tokio::test(flavor = "multi_thread")]
async fn a_passage_with_two_voices_is_split_and_stays_split_once() {
    let (_dir, state) = state();
    let id = "20261210-050000-aaaaaa";
    meeting_with_a_long_passage(&state, id);
    let diarization = || diarization_with(vec![(0.0, 4.0, 0), (4.2, 12.0, 0), (12.2, 17.2, 1), (17.4, 30.0, 0)]);
    split_and_apply(&state, id, diarization(), fake(), Names::Fresh).await.unwrap();
    let first = passages(&state, id);
    assert_eq!(
        first,
        vec![(0, 0, 4_000, Some(0)), (1, 4_000, 12_100, Some(0)), (2, 12_100, 17_300, Some(1)), (3, 17_300, 24_000, Some(0)), (4, 24_000, 30_000, Some(0))]
    );
    let texts: Vec<String> = store::segments(&db(&state).unwrap(), id).unwrap().iter().map(|s| s["text"].as_str().unwrap().to_string()).collect();
    assert_eq!(texts[2], "5 secondes de parole");
    assert_eq!(texts[4], "Au revoir.");
    // Deuxième séparation, mêmes tours : ni coupe en cascade, ni doublon.
    split_and_apply(&state, id, diarization(), fake(), Names::Fresh).await.unwrap();
    assert_eq!(passages(&state, id), first);
}

/// Une réplique de moins d’une seconde ne coupe pas le passage, et le transcripteur n’est pas créé.
#[tokio::test(flavor = "multi_thread")]
async fn a_short_reply_does_not_split_the_passage() {
    let (_dir, state) = state();
    let id = "20261210-050000-bbbbbb";
    meeting_with_a_long_passage(&state, id);
    fn never() -> AppResult<Arc<dyn Transcriber>> {
        panic!("aucun passage à couper : pas de transcripteur")
    }
    let unused = async { never() };
    split_and_apply(&state, id, diarization_with(vec![(0.0, 12.0, 0), (12.0, 12.8, 1), (12.8, 30.0, 0)]), unused, Names::Fresh).await.unwrap();
    assert_eq!(passages(&state, id), vec![(0, 0, 4_000, Some(0)), (1, 4_000, 24_000, Some(0)), (2, 24_000, 30_000, Some(0))]);
}

/// Rend un texte vide pour un son de moins de 6 s.
struct Deaf;

impl Transcriber for Deaf {
    fn transcribe(&self, samples: Vec<f32>) -> BoxFuture<'_, Result<String, VoiceError>> {
        let seconds = samples.len() as f32 / 16_000.0;
        Box::pin(async move { Ok(if seconds < 6.0 { String::new() } else { format!("{seconds:.0} secondes de parole") }) })
    }
}

/// Un morceau qui revient sans texte garde les mots du passage : la coupe n’est plus abandonnée, rien ne se perd.
#[tokio::test(flavor = "multi_thread")]
async fn a_silent_piece_keeps_the_words_of_the_passage() {
    let (_dir, state) = state();
    let id = "20261230-100000-e2e2e2";
    meeting_with_a_long_passage(&state, id);
    let word = |start: u64, text: &str| crate::voice::stt::Word(start, start + 400, text.into());
    let words = [word(5_000, "Un"), word(6_000, "long"), word(7_000, "passage"), word(13_000, "où"), word(14_000, "deux"), word(15_000, "voix"), word(20_000, "parlent.")];
    store::set_segment_words(&db(&state).unwrap(), id, 1, &words).unwrap();
    let diarization = diarization_with(vec![(0.0, 12.0, 0), (12.2, 17.2, 1), (17.4, 30.0, 0)]);
    let deaf = std::future::ready(Ok(Arc::new(Deaf) as Arc<dyn Transcriber>));
    split_and_apply(&state, id, diarization, deaf, Names::Fresh).await.unwrap();
    let segments = store::segments(&db(&state).unwrap(), id).unwrap();
    let read: Vec<(&str, i64)> = segments.iter().map(|s| (s["text"].as_str().unwrap(), s["speaker"].as_i64().unwrap())).collect();
    assert_eq!(read, [("Bonjour.", 0), ("8 secondes de parole", 0), ("où deux voix", 1), ("7 secondes de parole", 0), ("Au revoir.", 0)]);
}

/// Si un morceau ne se transcrit pas, ou s’il n’y a pas de transcripteur, le passage reste entier avec sa voix
/// majoritaire : aucun texte n’est perdu.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_retranscription_keeps_the_whole_passage() {
    let (_dir, state) = state();
    let id = "20261210-050000-cccccc";
    meeting_with_a_long_passage(&state, id);
    let turns = vec![(0.0, 12.0, 0), (12.2, 17.2, 1), (17.4, 30.0, 0)];
    let broken = std::future::ready(Ok(Arc::new(Broken) as Arc<dyn Transcriber>));
    split_and_apply(&state, id, diarization_with(turns.clone()), broken, Names::Fresh).await.unwrap();
    let whole = vec![(0, 0, 4_000, Some(0)), (1, 4_000, 24_000, Some(0)), (2, 24_000, 30_000, Some(0))];
    assert_eq!(passages(&state, id), whole);
    assert_eq!(store::segments(&db(&state).unwrap(), id).unwrap()[1]["text"], "Un long passage où deux voix parlent.");
    let missing = std::future::ready(Err::<Arc<dyn Transcriber>, _>(AppError::new("modèle absent")));
    split_and_apply(&state, id, diarization_with(turns), missing, Names::Fresh).await.unwrap();
    assert_eq!(passages(&state, id), whole);
}

/// Rejoue la séparation des voix complète (diarisation, coupe des passages, retranscription, attribution) sur des
/// réunions réelles, dans une COPIE du dossier de données. Ignoré par défaut :
/// `MEETING_REPLAY_DIR=<copie> MEETING_REPLAY_IDS=<id,id> ALFRED_TEST_WORKER=<exécutable d’Alfred>
///  cargo test --lib replay_real_meetings -- --ignored --nocapture`.
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn replay_real_meetings() {
    let data = PathBuf::from(std::env::var("MEETING_REPLAY_DIR").expect("MEETING_REPLAY_DIR"));
    let state = AppState::new(&data).unwrap();
    let model = crate::voice::dictation_models::find("large-v3-turbo").and_then(|level| level.path()).expect("Whisper large-v3-turbo dans le cache");
    let config = crate::voice::VoiceConfig { whisper_model: model, language: "fr".into(), ..Default::default() };
    let program = PathBuf::from(std::env::var("ALFRED_TEST_WORKER").expect("ALFRED_TEST_WORKER"));
    let dictation = Arc::new(crate::voice::dictation::LocalDictation::with_program(&config, program));
    let ids: Vec<String> = std::env::var("MEETING_REPLAY_IDS").expect("MEETING_REPLAY_IDS").split(',').map(str::to_string).collect();
    let wavs: Vec<PathBuf> = ids.iter().map(|id| audio_path(&state, id)).collect();
    let results = tokio::task::spawn_blocking(move || diarize::diarize_with_hub_models(&wavs)).await.unwrap();
    for (id, (diarization, diarized)) in ids.iter().map(String::as_str).zip(results) {
        eprintln!("=== {id} : diarisation {:.2} s, {} locuteurs", diarized.as_secs_f64(), diarization.embeddings.len());
        for turn in &diarization.turns {
            eprintln!("  tour {:7.2} → {:7.2}  voix {}", turn.start, turn.end, turn.speaker);
        }
        let before = store::segments(&db(&state).unwrap(), id).unwrap().len();
        let started = Instant::now();
        let transcriber = dictation.clone() as Arc<dyn Transcriber>;
        split_and_apply(&state, id, diarization, std::future::ready(Ok(transcriber)), Names::Fresh).await.unwrap();
        let after = store::segments(&db(&state).unwrap(), id).unwrap();
        eprintln!("  coupe et attribution {:.2} s : {before} → {} passages", started.elapsed().as_secs_f64(), after.len());
        for s in &after {
            let text: String = s["text"].as_str().unwrap_or_default().chars().take(60).collect();
            eprintln!(
                "  {:3} {:7.2} → {:7.2}  voix {}  {text}",
                s["idx"],
                s["startMs"].as_f64().unwrap_or(0.0) / 1000.0,
                s["endMs"].as_f64().unwrap_or(0.0) / 1000.0,
                s["speaker"]
            );
        }
        let speakers = store::speakers(&db(&state).unwrap(), id).unwrap();
        eprintln!("  locuteurs : {}", speakers.iter().map(|s| format!("{} ({} ms)", s["name"].as_str().unwrap_or("?"), s["speechMs"])).collect::<Vec<_>>().join(", "));
    }
    dictation.shutdown().await;
}

/// Le modèle de transcription des réunions est celui de Modèles d’IA (ici Parakeet Ultra), pas un Whisper à part.
/// Absent, il est nommé, avec où le télécharger.
#[test]
fn meetings_transcribe_with_the_model_chosen_in_ai_models() {
    let (_dir, state) = state();
    let mut config = crate::voice::load_config(&state).unwrap();
    config.whisper_level = Some("parakeet-ultra".into());
    crate::voice::save_config(&state, &config).unwrap();
    let shown = models(&state).unwrap();
    assert_eq!(shown["settings"]["model"], "parakeet-ultra", "{shown}");
    assert_eq!(shown["transcription"]["recommended"], "parakeet-ultra", "{shown}");
    if crate::voice::dictation_models::find("parakeet-ultra").unwrap().path().is_none() {
        let error = transcription_model(&state).unwrap_err().message;
        assert!(error.contains("Parakeet Ultra") && error.contains("Réglages › Modèles"), "{error}");
        assert!(!error.contains("Whisper"), "{error}");
    }

    // Un modèle choisi qui manque encore (retenu par Modèles d’IA) est celui que l’erreur nomme.
    crate::ai::ai_local::write_wanted(&state, Capability::Transcription, Some("qwen3-asr-0.6b")).unwrap();
    assert_eq!(models(&state).unwrap()["settings"]["model"], "qwen3-asr-0.6b");
    config.whisper_level = None;
    crate::voice::save_config(&state, &config).unwrap();
    let error = transcription_model(&state).unwrap_err().message;
    assert!(error.contains("Qwen3-ASR 0.6B"), "{error}");
}

/// L’ancien modèle propre aux réunions est repris une fois si rien n’était choisi, puis oublié ; un choix fait dans
/// Modèles d’IA l’emporte toujours.
#[test]
fn the_old_meetings_model_is_adopted_only_when_nothing_is_chosen() {
    let (_dir, state) = state();
    let old = json!({ "model": "medium", "language": "en", "systemAudio": false });
    crate::kernel::app_db::set_setting(&db(&state).unwrap(), SETTING, &old).unwrap();
    let read = settings(&state).unwrap();
    assert_eq!((read.language.as_str(), read.system_audio, read.model.as_str()), ("en", false, ""));
    let config = crate::voice::load_config(&state).unwrap();
    let adopted = config.whisper_level.or_else(|| crate::ai::ai_local::read_wanted(&state, Capability::Transcription));
    assert_eq!(adopted.as_deref(), Some("medium"));
    let stored = crate::kernel::app_db::get_setting(&db(&state).unwrap(), SETTING).unwrap().unwrap();
    assert!(stored.get("model").is_none(), "{stored}");

    // Déjà un choix : l’ancien modèle des réunions ne le remplace pas.
    let (_other, state) = self::state();
    let mut config = crate::voice::load_config(&state).unwrap();
    config.whisper_level = Some("parakeet-ultra".into());
    crate::voice::save_config(&state, &config).unwrap();
    crate::kernel::app_db::set_setting(&db(&state).unwrap(), SETTING, &json!({ "model": "large-v3-turbo" })).unwrap();
    settings(&state).unwrap();
    assert_eq!(crate::voice::load_config(&state).unwrap().whisper_level.as_deref(), Some("parakeet-ultra"));
    assert_eq!(crate::ai::ai_local::read_wanted(&state, Capability::Transcription), None);
}

/// Le son d’une réunion se relit par tranches : le PCM demandé, 60 s au plus, rien après la fin.
#[tokio::test(flavor = "multi_thread")]
async fn the_audio_of_a_meeting_is_read_by_slices() {
    use base64::Engine as _;
    let (_dir, state) = state();
    let id = "20261215-100000-aaaaaa";
    meeting_with_a_long_passage(&state, id);
    let rate = u64::from(SAMPLE_RATE as u32) / 1000;
    let total = std::fs::metadata(audio_path(&state, id)).unwrap().len().saturating_sub(44) / 2 / rate;
    let bytes = |slice: &Value| base64::engine::general_purpose::STANDARD.decode(slice["pcm"].as_str().unwrap()).unwrap();
    let slice = audio_slice(&state, id, 1_000, 3_000).unwrap();
    assert_eq!((slice["startMs"].as_u64(), slice["endMs"].as_u64(), slice["sampleRate"].as_u64()), (Some(1_000), Some(3_000), Some(16_000)));
    assert_eq!(bytes(&slice).len() as u64, 2_000 * rate * 2);
    // Deux tranches qui se suivent valent la tranche entière.
    let halves = [audio_slice(&state, id, 1_000, 2_000).unwrap(), audio_slice(&state, id, 2_000, 3_000).unwrap()].iter().flat_map(bytes).collect::<Vec<u8>>();
    assert_eq!(halves, bytes(&slice));
    // Au-delà de la fin : ce qui reste, puis rien.
    assert_eq!(audio_slice(&state, id, 0, u64::MAX).unwrap()["endMs"].as_u64(), Some(total.min(AUDIO_SLICE_MS)));
    let after = audio_slice(&state, id, total + 5_000, total + 6_000).unwrap();
    assert_eq!((after["startMs"].as_u64(), after["endMs"].as_u64(), after["pcm"].as_str()), (Some(total + 5_000), Some(total + 5_000), Some("")));
    assert_eq!(bytes(&audio_slice(&state, id, 3_000, 1_000).unwrap()).len(), 0);
    // Un identifiant qui sortirait du dossier est refusé.
    assert!(audio_slice(&state, "../alfred", 0, 1_000).is_err());
}

/// Une voix nommée garde un extrait de sa réunion source : il survit à la suppression de la réunion, se réécoute
/// depuis les voix connues, et part avec la voix oubliée. Renommer une voix renomme ses locuteurs partout ; un nom
/// déjà pris par une autre voix est refusé.
#[tokio::test(flavor = "multi_thread")]
async fn a_known_voice_keeps_a_clip_and_can_be_renamed_or_forgotten() {
    let (_dir, state) = state();
    let id = "20261213-100000-aaaaaa";
    let other = "20261213-110000-bbbbbb";
    meeting_with_a_long_passage(&state, id);
    meeting_with_a_long_passage(&state, other);
    let turn = |start: f64, end: f64, speaker: usize| diarize::Turn { start, end, speaker };
    let diarization = Diarization {
        turns: vec![turn(0.0, 4.0, 0), turn(4.0, 24.0, 1), turn(24.0, 30.0, 0)],
        embeddings: vec![vec![1.0, 0.0, 0.0], vec![0.0, 1.0, 0.0]],
        ..Default::default()
    };
    for meeting in [id, other] {
        apply_diarization(&state, meeting, &diarization, Names::Fresh, true).unwrap();
    }
    name_speaker(&state, id, 1, "Marie", true).unwrap();
    name_speaker(&state, id, 0, "Paul", true).unwrap();
    // Dans l’autre réunion, Marie est reconnue par sa voix.
    apply_diarization(&state, other, &diarization, Names::Fresh, true).unwrap();
    assert_eq!(get(&state, other).unwrap()["speakers"][1]["name"], "Marie");
    let list = voices(&state).unwrap();
    let marie = list.as_array().unwrap().iter().find(|v| v["name"] == "Marie").unwrap().clone();
    let voice = marie["id"].as_str().unwrap().to_string();
    assert_eq!((marie["sourceMeeting"].as_str(), marie["sourceTitle"].as_str(), marie["hasSample"].as_bool()), (Some(id), Some("Point"), Some(true)));
    assert!(marie["updatedAt"].is_string());
    // L’extrait : 6 s au milieu de son passage de 4 à 24 s, PCM 16 bits.
    let sample = known_voice_sample(&state, &voice).unwrap();
    assert_eq!((sample["startMs"].as_u64(), sample["endMs"].as_u64(), sample["sampleRate"].as_u64()), (Some(0), Some(6_000), Some(16_000)));
    assert_eq!(sample["pcm"], voice_sample(&state, id, 1).unwrap()["pcm"]);
    // La réunion source supprimée : l’extrait reste, la source n’a plus de titre.
    store::delete(&db(&state).unwrap(), id).unwrap();
    assert!(known_voice_sample(&state, &voice).is_ok());
    let marie = voices(&state).unwrap().as_array().unwrap().iter().find(|v| v["id"] == voice.as_str()).unwrap().clone();
    assert_eq!((marie["sourceTitle"].clone(), marie["hasSample"].as_bool()), (Value::Null, Some(true)));
    // Renommer : la voix et ses locuteurs, dans toutes les réunions.
    rename_voice(&state, &voice, "  Marie Curie ").unwrap();
    assert_eq!(get(&state, other).unwrap()["speakers"][1]["name"], "Marie Curie");
    assert_eq!(store::voices(&db(&state).unwrap()).unwrap().iter().filter(|v| v.name == "Marie Curie").count(), 1);
    // Un nom déjà pris (même casse différente) est refusé, sans rien changer.
    let refused = rename_voice(&state, &voice, "paul").unwrap_err();
    assert!(refused.message.contains("déjà le nom d’une autre voix"), "{}", refused.message);
    assert!(rename_voice(&state, &voice, "  ").is_err());
    assert_eq!(get(&state, other).unwrap()["speakers"][1]["name"], "Marie Curie");
    // Oublier : plus de voix, plus d’extrait.
    let after = forget_known_voice(&state, &voice).unwrap();
    assert!(after.as_array().unwrap().iter().all(|v| v["id"] != voice.as_str()));
    assert!(!voice_clip_path(&state, &voice).unwrap().exists());
    assert!(known_voice_sample(&state, &voice).unwrap_err().message.starts_with("Pas d’extrait"));
    // Un identifiant qui sortirait du dossier est refusé.
    assert!(known_voice_sample(&state, "../alfred").is_err());
}

/// Le passage d’Alfred (AP-13) entre au compte rendu sous son nom, et la séparation des voix ne le touche pas.
#[tokio::test(flavor = "multi_thread")]
async fn alfreds_reply_keeps_his_name_through_diarization() {
    let (_dir, state) = state();
    let id = "20261220-100000-a1f4ed";
    {
        let db = db(&state).unwrap();
        store::create(&db, &store::NewMeeting { id, title: "Point", source: "record", status: "recording", language: "fr", model: "large-v3-turbo" }).unwrap();
        store::add_segment(&db, id, 0, 4_000, "Alfred, quand livre-t-on ?").unwrap();
        store::add_alfred_segment(&db, id, 4_000, 6_000, "Ici Alfred. La livraison est prévue jeudi.").unwrap();
        store::add_segment(&db, id, 6_000, 9_000, "Merci.").unwrap();
        let spans = store::segment_spans(&db, id).unwrap();
        assert_eq!(spans.iter().map(|span| span.idx).collect::<Vec<_>>(), vec![0, 2], "la voix d’Alfred ne se sépare pas");
    }
    let diarization = Diarization {
        turns: vec![diarize::Turn { start: 0.0, end: 4.0, speaker: 0 }, diarize::Turn { start: 6.0, end: 9.0, speaker: 1 }],
        embeddings: vec![vec![1.0, 0.0, 0.0], vec![0.0, 1.0, 0.0]],
        ..Default::default()
    };
    apply_diarization(&state, id, &diarization, Names::Fresh, true).unwrap();
    let meeting = get(&state, id).unwrap();
    assert_eq!(meeting["segments"][0]["speaker"], 0);
    assert_eq!(meeting["segments"][1]["speaker"], alfred::ALFRED_SPEAKER);
    assert_eq!(meeting["segments"][2]["speaker"], 1);
    let alfred_row = meeting["speakers"].as_array().unwrap().iter().find(|speaker| speaker["speaker"] == alfred::ALFRED_SPEAKER).cloned();
    assert_eq!(alfred_row.map(|speaker| speaker["name"].clone()), Some(json!("Alfred")));
    assert!(name_speaker(&state, id, alfred::ALFRED_SPEAKER, "Paul", false).is_err(), "Alfred ne se renomme pas");
    let (transcript, passages) = alfred::read_recent(&db(&state).unwrap(), id, 0).unwrap();
    assert_eq!(passages, 3);
    assert!(transcript.contains("[00:04] Alfred : Ici Alfred."), "{transcript}");
}

/// Casque ou haut-parleurs : une réponse au micro pendant une longue phrase de la visio garde son texte, lu sur sa
/// piste, et va à la voix du micro, même si la visio parle bien plus longtemps au même moment.
#[tokio::test(flavor = "multi_thread")]
async fn a_microphone_passage_never_goes_to_a_voice_of_the_call() {
    let (_dir, state) = state();
    let id = "20261223-100000-aaaaaa";
    std::fs::create_dir_all(dir(&state, id)).unwrap();
    store::create(&db(&state).unwrap(), &store::NewMeeting { id, title: "Visio", source: "record", status: "recording", language: "fr", model: "large-v3-turbo" }).unwrap();
    let mut tracks = audio_file::create(&dir(&state, id).join("tracks.wav"), 2).unwrap();
    write_tracks(&mut tracks, &tone(2.0), &vec![0.0; 32_000]).unwrap();
    tracks.finalize().unwrap();
    let (sender, receiver) = mpsc::unbounded_channel();
    for (start, end, track) in [(0, 32_000, 1), (0, 32_000, 0), (32_000, 48_000, 0)] {
        sender.send(Chunk { start, end, track: Some(track) }.into()).unwrap();
    }
    drop(sender);
    let heard = Arc::new(Levels::default());
    transcribe_chunks(state.clone(), id.into(), Ok(heard.clone()), receiver).await;
    assert_eq!(*heard.0.lock().unwrap(), ["muet", "voix", "vide"], "chaque morceau se lit sur sa piste");
    let diarization = Diarization {
        turns: vec![
            diarize::Turn { start: 0.0, end: 2.0, speaker: 0 },
            diarize::Turn { start: 0.5, end: 0.9, speaker: 1 },
        ],
        embeddings: vec![vec![1.0, 0.0], vec![0.0, 1.0]],
        sources: vec![diarize::cluster::Source::System, diarize::cluster::Source::Mic],
    };
    apply_diarization(&state, id, &diarization, Names::Fresh, true).unwrap();
    // Le dernier passage du micro n’a pas de tour de parole : le micro n’a qu’une voix, c’est elle.
    let speakers: Vec<i64> = store::segments(&db(&state).unwrap(), id).unwrap().iter().map(|s| s["speaker"].as_i64().unwrap()).collect();
    assert_eq!(speakers, [0, 1, 1]);
}

/// Un passage de deux voix, avec le temps de ses mots : à la fin, chaque mot va à sa voix, sans retranscrire. La demande
/// à Alfred reste sur le premier morceau, et un passage sans temps de mots garde une seule voix.
#[tokio::test(flavor = "multi_thread")]
async fn a_passage_of_two_voices_is_cut_between_its_words() {
    let (_dir, state) = state();
    let id = "20261230-100000-c0c0c0";
    store::create(&db(&state).unwrap(), &store::NewMeeting { id, title: "Point", source: "record", status: "recording", language: "fr", model: "parakeet-ultra" }).unwrap();
    {
        let db = db(&state).unwrap();
        store::add_segment(&db, id, 0, 4_000, "Tu viens ? Oui.").unwrap();
        let word = |start, end, text: &str| crate::voice::stt::Word(start, end, text.into());
        store::set_segment_words(&db, id, 0, &[word(200, 800, "Tu"), word(800, 1_900, "viens"), word(1_900, 2_000, "?"), word(2_400, 2_900, "Oui.")]).unwrap();
        store::set_ask(&db, id, 0, "Alfred", "asked").unwrap();
        store::add_segment(&db, id, 4_000, 8_000, "Sans temps de mots.").unwrap();
    }
    let turns = vec![diarize::Turn { start: 0.0, end: 2.0, speaker: 0 }, diarize::Turn { start: 2.3, end: 3.0, speaker: 1 }, diarize::Turn { start: 4.0, end: 8.0, speaker: 0 }];
    let diarization = Diarization { turns, embeddings: vec![vec![1.0, 0.0], vec![0.0, 1.0]], ..Default::default() };
    for _ in 0..2 {
        apply_diarization(&state, id, &diarization, Names::Fresh, true).unwrap();
        let segments = store::segments(&db(&state).unwrap(), id).unwrap();
        let read: Vec<(&str, i64, i64)> = segments.iter().map(|s| (s["text"].as_str().unwrap(), s["startMs"].as_i64().unwrap(), s["speaker"].as_i64().unwrap())).collect();
        assert_eq!(read, [("Tu viens ?", 0, 0), ("Oui.", 2_150, 1), ("Sans temps de mots.", 4_000, 0)]);
        assert_eq!(segments[0]["ask"]["agent"], "Alfred");
        assert!(segments[1].get("ask").is_none());
    }
}

/// En direct, la coupe suit chaque passe. Un passage que le modèle n’a pas entendu jusqu’au bout reste entier et sans
/// nom ; il est coupé à la passe qui l’entend.
#[tokio::test(flavor = "multi_thread")]
async fn a_passage_not_yet_heard_waits_without_a_name() {
    let (_dir, state) = state();
    let id = "20261230-100000-d1d1d1";
    store::create(&db(&state).unwrap(), &store::NewMeeting { id, title: "Point", source: "record", status: "recording", language: "fr", model: "parakeet-ultra" }).unwrap();
    {
        let db = db(&state).unwrap();
        let word = |start, end, text: &str| crate::voice::stt::Word(start, end, text.into());
        store::add_segment(&db, id, 0, 4_000, "Bonjour. Salut.").unwrap();
        store::set_segment_words(&db, id, 0, &[word(200, 900, "Bonjour."), word(2_400, 3_000, "Salut.")]).unwrap();
        store::add_segment(&db, id, 4_000, 9_000, "Je commence, d’accord.").unwrap();
        store::set_segment_words(&db, id, 1, &[word(4_200, 5_000, "Je"), word(5_000, 6_000, "commence,"), word(8_000, 8_600, "d’accord.")]).unwrap();
    }
    let turn = |start, end, speaker| diarize::Turn { start, end, speaker };
    let read = || {
        let segments = store::segments(&db(&state).unwrap(), id).unwrap();
        segments.iter().map(|s| (s["text"].as_str().unwrap().to_string(), s["speaker"].as_i64())).collect::<Vec<_>>()
    };
    let text = |text: &str, speaker| (text.to_string(), speaker);
    let embeddings = vec![vec![1.0, 0.0], vec![0.0, 1.0]];
    let early = Diarization { turns: vec![turn(0.0, 1.0, 0), turn(2.3, 3.1, 1), turn(4.1, 5.5, 0)], embeddings: embeddings.clone(), ..Default::default() };
    apply_diarization(&state, id, &early, Names::KeepNumbers, false).unwrap();
    assert_eq!(read(), [text("Bonjour.", Some(0)), text("Salut.", Some(1)), text("Je commence, d’accord.", None)]);
    let later = Diarization { turns: vec![turn(0.0, 1.0, 0), turn(2.3, 3.1, 1), turn(4.1, 6.1, 0), turn(7.9, 8.7, 1)], embeddings, ..Default::default() };
    apply_diarization(&state, id, &later, Names::KeepNumbers, false).unwrap();
    assert_eq!(read(), [text("Bonjour.", Some(0)), text("Salut.", Some(1)), text("Je commence,", Some(0)), text("d’accord.", Some(1))]);
}

/// Dit si le son reçu est une voix, un silence ou rien.
#[derive(Default)]
struct Levels(Mutex<Vec<&'static str>>);

impl Transcriber for Levels {
    fn transcribe(&self, samples: Vec<f32>) -> BoxFuture<'_, Result<String, VoiceError>> {
        let level = if samples.is_empty() { "vide" } else if capture::rms(&samples) > 0.01 { "voix" } else { "muet" };
        self.0.lock().unwrap().push(level);
        Box::pin(async move { Ok(format!("Un passage {level}.")) })
    }
}

/// Des haut-parleurs reconnus après quelques secondes : le début de la visio, écrit aussi au micro, n’y reste pas. La
/// réponse de l’utilisateur au même moment reste, comme tout passage plus tardif.
#[tokio::test(flavor = "multi_thread")]
async fn the_call_written_twice_before_the_echo_is_known_is_kept_once() {
    let (_dir, state) = state();
    let id = "20261223-110000-bbbbbb";
    std::fs::create_dir_all(dir(&state, id)).unwrap();
    {
        let db = db(&state).unwrap();
        store::create(&db, &store::NewMeeting { id, title: "Visio", source: "record", status: "recording", language: "fr", model: "large-v3-turbo" }).unwrap();
        for (start, end, track, text) in [
            (0, 5_000, 1, "Bonjour à tous, on commence par le budget de janvier."),
            (0, 5_000, 0, "Bonjour à tous, on commence par le budget de janvier"),
            (5_000, 9_000, 0, "Oui, bonjour, je vous entends bien."),
            (60_000, 65_000, 1, "Le budget de janvier est validé."),
            (60_000, 65_000, 0, "Le budget de janvier est validé."),
        ] {
            let idx = store::add_segment(&db, id, start, end, text).unwrap();
            store::set_segment_track(&db, id, idx, Some(track)).unwrap();
        }
    }
    let (sender, receiver) = mpsc::unbounded_channel();
    sender.send(Item::Unsure { from_ms: 0, to_ms: 6_000 }).unwrap();
    drop(sender);
    transcribe_chunks(state.clone(), id.into(), Ok(Arc::new(Levels::default())), receiver).await;
    let left: Vec<i64> = store::segments(&db(&state).unwrap(), id).unwrap().iter().map(|s| s["idx"].as_i64().unwrap()).collect();
    assert_eq!(left, [0, 2, 3, 4]);
    assert_eq!(store::search(&db(&state).unwrap(), "commence", 10).unwrap().len(), 1);
}

mod naming_tests;
mod scrub_tests;

/// AP-146 : la conversation s’enregistre comme une réunion, puis son son s’efface à 7 jours. Le texte reste ; une réunion
/// ordinaire n’est pas touchée ; Alfred resté fermé efface à son retour.
#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_loses_its_sound_after_seven_days_and_keeps_its_text() {
    let _one = ONE_RECORDING.lock().await;
    let (_dir, state) = state();
    let mut ids = Vec::new();
    for kind in [Kind::Meeting, Kind::Conversation { silence_ms: 700 }] {
        let mic = capture::Queue::default();
        mic.lock().unwrap().extend(tone(1.0));
        let (ready, answer) = std::sync::mpsc::channel();
        ready.send(Err("aucune sortie son".into())).unwrap();
        let open = move |_| Ok(capture::Opened::fake(mic, answer));
        let started = start_recording_of(&state, kind, None, None, Vec::new(), open).await.unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        stop_recording(&state).unwrap();
        let id = started["id"].as_str().unwrap().to_string();
        for _ in 0..500 {
            if activity().recording.is_none() && !activity().busy.contains_key(&id) && meeting_of(&db(&state).unwrap(), &id).unwrap()["status"] == "ready" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        std::fs::write(audio_path(&state, &id), b"son").unwrap();
        ids.push(id);
    }
    let (meeting, conversation) = (ids[0].clone(), ids[1].clone());
    let read = |id: &str| meeting_of(&db(&state).unwrap(), id).unwrap();
    assert_eq!((&read(&meeting)["kind"], &read(&conversation)["kind"]), (&json!("reunion"), &json!("conversation")));
    assert!(read(&conversation)["title"].as_str().unwrap().starts_with("Conversation du "), "{}", read(&conversation));
    store::add_segment(&db(&state).unwrap(), &conversation, 0, 1_000, "Bonjour").unwrap();
    store::set_ask(&db(&state).unwrap(), &conversation, 0, "Alfred", "entrusted").unwrap();

    let now = chrono::Utc::now();
    assert_eq!(erase_old_sound(&state, now + chrono::Duration::days(6)).unwrap(), 0);
    assert!(audio_path(&state, &conversation).exists());
    // Dix jours sans ouvrir Alfred.
    assert_eq!(erase_old_sound(&state, now + chrono::Duration::days(10)).unwrap(), 1);
    assert!(!audio_path(&state, &conversation).exists() && audio_path(&state, &meeting).exists());
    let segments = store::segments(&db(&state).unwrap(), &conversation).unwrap();
    assert_eq!(segments[0]["text"], "Bonjour");
    assert_eq!(segments[0]["ask"]["state"], "entrusted", "{}", segments[0]);
    assert_eq!(erase_old_sound(&state, now + chrono::Duration::days(11)).unwrap(), 0);
}

/// AP-146 : au casque, la voix d’Alfred ne vient que par le son du système. Lui se tait à l’enregistrement, le micro
/// reste entendu et parler la coupe.
#[tokio::test(flavor = "multi_thread")]
async fn with_a_headset_the_user_can_cut_alfred_off() {
    let _one = ONE_RECORDING.lock().await;
    let control = alfred::started("essai-casque", "Conversation");
    let mut spoke = alfred::mask_headset("Il est midi.").unwrap();
    let mut cutter = cutter::Cutter::default();
    let mut seed = 3;
    // Une demi-seconde de calme d’abord : la détection apprend le bruit de la pièce.
    let mut voice = crate::voice::api::vad::tests::noise(500, 0.003, &mut seed);
    voice.extend(crate::voice::api::vad::tests::voice(1_500, &mut seed));
    let (mut total, mut heard) = (0, 0.0_f32);
    for frame in voice.chunks(800) {
        let (mut mic, mut system) = (frame.to_vec(), frame.to_vec());
        control.tick(&mut cutter, total, &mut mic, &mut system, &mut |_| {});
        total += frame.len() as u64;
        heard += mic.iter().map(|sample| sample.abs()).sum::<f32>();
        assert!(system.iter().all(|sample| *sample == 0.0), "la voix d’Alfred n’est pas transcrite");
    }
    assert!(heard > 0.0);
    assert!(spoke.try_recv().is_ok(), "parler coupe la voix");
    alfred::mask_end();
    alfred::ended("essai-casque");
}
