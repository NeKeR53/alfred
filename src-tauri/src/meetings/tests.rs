use super::*;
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

fn tone(seconds: f32) -> Vec<f32> {
    (0..(seconds * 16_000.0) as usize).map(|i| 0.2 * (i as f32 * 0.07).sin()).collect()
}

/// Une réunion enregistrée : son écrit, découpé, transcrit dans l’ordre, segments en base et poussés à la page.
#[tokio::test(flavor = "multi_thread")]
async fn chunks_are_transcribed_in_order_and_pushed_to_the_page() {
    let (_dir, state) = state();
    let id = "20261208-100000-abcdef";
    std::fs::create_dir_all(dir(&state, id)).unwrap();
    store::create(&*db(&state).unwrap(), &store::NewMeeting { id, title: "Essai", source: "record", status: "recording", language: "fr", model: "large-v3-turbo" }).unwrap();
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
            sender.send(chunk).unwrap();
        }
    }
    if let Some(chunk) = chunker.finish() {
        sender.send(chunk).unwrap();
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
    store::create(&*db(&state).unwrap(), &store::NewMeeting { id, title: "Essai", source: "record", status: "recording", language: "fr", model: "large-v3-turbo" }).unwrap();
    let (sender, receiver) = mpsc::unbounded_channel();
    sender.send(Chunk { start: 0, end: 16_000 }).unwrap();
    drop(sender);
    transcribe_chunks(state.clone(), id.into(), Err(AppError::new("Le modèle Whisper large-v3-turbo n’est pas téléchargé.")), receiver).await;
    let meeting = store::get(&db(&state).unwrap(), id).unwrap();
    assert!(meeting["notice"].as_str().unwrap().contains("pas téléchargé"), "{meeting}");
}

fn voice(id: &str, name: &str, embedding: Vec<f32>) -> store::Voice {
    store::Voice { id: id.into(), name: name.into(), embedding, samples: 1 }
}

#[test]
fn recorded_voices_are_recognized_once_each_above_the_threshold() {
    let voices = vec![voice("v1", "Marie", vec![1.0, 0.0, 0.0]), voice("v2", "Paul", vec![0.0, 1.0, 0.0])];
    let speakers = vec![vec![0.9, 0.3, 0.0], vec![0.95, 0.1, 0.0], vec![0.1, 0.2, 1.0], vec![0.1, 0.9, 0.1]];
    let names = recognize(&voices, &speakers);
    // Les deux premiers ressemblent à Marie : seul le plus proche la reçoit.
    assert_eq!(names[0], None);
    assert_eq!(names[1].as_ref().map(|n| n.1.as_str()), Some("Marie"));
    assert_eq!(names[2], None);
    assert_eq!(names[3].as_ref().map(|n| n.1.as_str()), Some("Paul"));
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
        turns: vec![providers::Turn { start: 0.0, end: 4.0, speaker: 0 }, providers::Turn { start: 4.2, end: 9.0, speaker: 1 }],
        embeddings: vec![a, b],
    };
    apply_diarization(&state, first, &diarization(vec![1.0, 0.0, 0.1], vec![0.0, 1.0, 0.0])).unwrap();
    let meeting = get(&state, first).unwrap();
    assert_eq!(meeting["segments"][0]["speaker"], 0);
    assert_eq!(meeting["segments"][1]["speaker"], 1);
    assert_eq!(meeting["speakers"][1]["name"], "Locuteur 2");
    name_speaker(&state, first, 0, "Marie", true).unwrap();
    // Même voix, légèrement différente, et dans l’autre ordre.
    apply_diarization(&state, second, &diarization(vec![0.0, 0.9, 0.2], vec![0.95, 0.05, 0.12])).unwrap();
    let meeting = get(&state, second).unwrap();
    assert_eq!(meeting["speakers"][1]["name"], "Marie");
    assert_eq!(meeting["speakers"][0]["name"], "Locuteur 1");
    let voices = voices(&state).unwrap();
    assert_eq!(voices.as_array().unwrap().len(), 1);
    // Nommer à nouveau « marie » complète la même voix.
    name_speaker(&state, second, 1, "marie", true).unwrap();
    assert_eq!(store::voices(&db(&state).unwrap()).unwrap()[0].samples, 2);
    store::forget_voice(&db(&state).unwrap(), voices[0]["id"].as_str().unwrap()).unwrap();
    apply_diarization(&state, second, &diarization(vec![0.0, 0.9, 0.2], vec![0.95, 0.05, 0.12])).unwrap();
    assert_eq!(get(&state, second).unwrap()["speakers"][1]["name"], "Locuteur 2");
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
    let docx = crate::office::render_docx(Some("Comité"), &blocks).unwrap();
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
    let (state, _dir) = crate::clients::testing::test_state();
    let subject = crate::clients::testing::page_subject("reunions");
    {
        let space = state.space().unwrap().root.to_string_lossy().to_string();
        let db = state.app_db.lock().unwrap();
        crate::app_db::grant(&db, &space, &subject.key(), "meetings:read").unwrap();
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
    store::create(&*db(&state).unwrap(), &store::NewMeeting { id, title: "Essai", source: "record", status: "recording", language: "fr", model: "large-v3-turbo" }).unwrap();
    let transcription = tokio::spawn(async {});
    let runtime = tokio::runtime::Handle::current();
    let thread_state = state.clone();
    let next = std::thread::spawn(move || after_recording(&runtime, thread_state, id.to_string(), Ok(()), transcription))
        .join()
        .expect("le fil de l’enregistreur ne panique pas");
    next.await.unwrap();
    assert_eq!(store::get(&db(&state).unwrap(), id).unwrap()["status"], "ready");
}
