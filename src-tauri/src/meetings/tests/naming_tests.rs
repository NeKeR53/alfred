//! Nommer, joindre, corriger, annuler et oublier des voix : ce que l’utilisateur a dit survit à chaque passe.

use super::super::asking::{self, Why};
use super::super::identity::{self, Kind};
use super::super::naming::{self, Who};
use super::*;

const ID: &str = "20261223-100000-aaaaaa";

fn turn(start: f64, end: f64, speaker: usize) -> providers::Turn {
    providers::Turn { start, end, speaker }
}

fn axis(at: usize) -> Vec<f32> {
    (0..4).map(|i| if i == at { 1.0 } else { 0.0 }).collect()
}

fn found(turns: Vec<providers::Turn>, voices: &[usize]) -> Diarization {
    Diarization { turns, embeddings: voices.iter().map(|at| axis(*at)).collect(), ..Default::default() }
}

/// Une réunion de `count` passages de 5 s.
fn meeting(state: &AppState, id: &str, count: u64) {
    std::fs::create_dir_all(dir(state, id)).unwrap();
    let db = db(state).unwrap();
    store::create(&db, &store::NewMeeting { id, title: "Point", source: "record", status: "recording", language: "fr", model: "essai" }).unwrap();
    for at in 0..count {
        store::add_segment(&db, id, at * 5_000, (at + 1) * 5_000, &format!("Passage {at}.")).unwrap();
    }
}

fn live(state: &AppState, diarization: &Diarization) {
    apply_diarization(state, ID, diarization, Names::KeepNumbers, false).unwrap();
}

fn last(state: &AppState, diarization: &Diarization) {
    apply_diarization(state, ID, diarization, Names::Inherit, true).unwrap();
    identity::drop_prints(&db(state).unwrap(), ID).unwrap();
}

/// Qui parle à chaque passage.
fn who(state: &AppState) -> Vec<String> {
    let meeting = get(state, ID).unwrap();
    let names: std::collections::HashMap<i64, String> =
        meeting["speakers"].as_array().unwrap().iter().map(|s| (s["speaker"].as_i64().unwrap(), s["name"].as_str().unwrap().to_string())).collect();
    meeting["segments"].as_array().unwrap().iter().map(|s| s["speaker"].as_i64().map_or("?".into(), |s| names[&s].clone())).collect()
}

fn prints(state: &AppState, id: &str) -> usize {
    db(state).unwrap().query_row("SELECT COUNT(*) FROM meeting_speakers WHERE meeting = ?1 AND LENGTH(embedding) > 0", [id], |row| row.get::<_, i64>(0)).unwrap() as usize
}

/// « Celui qui vient de parler, c’est Paul », avant que sa voix soit séparée : le nom attend, puis s’applique.
#[test]
fn a_name_said_too_early_waits_for_its_voice() {
    let (_dir, state) = state();
    meeting(&state, ID, 3);
    let named = naming::name(&state, ID, &Who::Last, " Paul ", false).unwrap();
    assert_eq!((named["waiting"].as_bool(), named["speaker"].as_i64()), (Some(true), None));
    assert_eq!(who(&state), ["?", "?", "Paul"], "le nom se voit tout de suite");
    live(&state, &found(vec![turn(0.0, 5.0, 0), turn(5.0, 10.0, 1)], &[0, 1]));
    assert_eq!(who(&state), ["Locuteur 1", "Locuteur 2", "Paul"]);
    // La voix 3 arrive : c’est Paul. À la fin, tout est renuméroté : c’est toujours lui.
    live(&state, &found(vec![turn(0.0, 5.0, 0), turn(5.0, 10.0, 1), turn(10.0, 15.0, 2)], &[0, 1, 2]));
    assert_eq!(who(&state), ["Locuteur 1", "Locuteur 2", "Paul"]);
    last(&state, &found(vec![turn(0.0, 5.0, 1), turn(5.0, 10.0, 2), turn(10.0, 15.0, 0)], &[2, 0, 1]));
    assert_eq!(who(&state), ["Locuteur 2", "Locuteur 3", "Paul"]);
}

/// En direct, la séparation est en retard : une phrase qu’elle n’a pas entendue n’est à personne, et la nommer ne nomme pas
/// son voisin.
#[test]
fn a_sentence_the_separation_has_not_heard_is_not_given_to_its_neighbour() {
    let (_dir, state) = state();
    meeting(&state, ID, 3);
    let two = found(vec![turn(0.0, 5.0, 0), turn(5.0, 10.0, 1)], &[0, 1]);
    live(&state, &two);
    assert_eq!(who(&state), ["Locuteur 1", "Locuteur 2", "?"]);
    naming::name(&state, ID, &Who::Last, "Paul", false).unwrap();
    assert_eq!(who(&state), ["Locuteur 1", "Locuteur 2", "Paul"]);
    live(&state, &two);
    assert_eq!(who(&state), ["Locuteur 1", "Locuteur 2", "Paul"]);
    // À la fin, un mot que la séparation n’a pas vu va à la voix la plus proche, comme avant.
    db(&state).unwrap().execute("DELETE FROM meeting_marks", []).unwrap();
    last(&state, &two);
    assert_eq!(who(&state), ["Locuteur 1", "Locuteur 2", "Locuteur 2"]);
}

/// Une voix jamais séparée ne perd pas le nom : il va à ses passages.
#[test]
fn a_name_without_a_voice_goes_to_its_passages_at_the_end() {
    let (_dir, state) = state();
    meeting(&state, ID, 2);
    naming::name(&state, ID, &Who::At(6_000), "Paul", false).unwrap();
    last(&state, &found(vec![turn(0.0, 5.0, 0)], &[0]));
    assert_eq!(who(&state), ["Locuteur 1", "Paul"]);
}

/// Donner à une voix le nom d’une autre les joint, à chaque passe et après la fin ; « Annuler » rend les deux.
#[test]
fn the_same_name_joins_two_voices_until_it_is_undone() {
    let (_dir, state) = state();
    meeting(&state, ID, 3);
    let three = found(vec![turn(0.0, 5.0, 0), turn(5.0, 10.0, 1), turn(10.0, 15.0, 2)], &[0, 1, 2]);
    live(&state, &three);
    naming::name(&state, ID, &Who::Speaker(0), "Paul", false).unwrap();
    let joined = naming::name(&state, ID, &Who::Speaker(2), "paul", false).unwrap();
    assert_eq!((joined["merged"].as_bool(), joined["speaker"].as_i64()), (Some(true), Some(0)));
    assert_eq!(who(&state), ["paul", "Locuteur 2", "paul"]);
    assert_eq!(joined["speakers"][0]["speechMs"], 10_000);
    live(&state, &three);
    assert_eq!(who(&state), ["paul", "Locuteur 2", "paul"]);
    naming::undo(&state, ID).unwrap();
    assert_eq!(who(&state), ["Paul", "Locuteur 2", "Locuteur 3"]);
    live(&state, &three);
    assert_eq!(who(&state), ["Paul", "Locuteur 2", "Locuteur 3"]);
    assert!(naming::undo(&state, ID).is_err(), "une seule fois");
    // De nouveau, puis la fin renumérote.
    naming::name(&state, ID, &Who::Speaker(2), "Paul", false).unwrap();
    last(&state, &found(vec![turn(0.0, 5.0, 2), turn(5.0, 10.0, 0), turn(10.0, 15.0, 1)], &[1, 2, 0]));
    assert_eq!(who(&state), ["Paul", "Locuteur 1", "Paul"]);
}

/// Deux voix sans nom sont la même personne : elles restent jointes, et un nom donné ensuite vaut pour les deux.
#[tokio::test(flavor = "multi_thread")]
async fn two_unnamed_voices_can_be_joined() {
    let (_dir, state) = state();
    meeting(&state, ID, 3);
    let three = found(vec![turn(0.0, 5.0, 0), turn(5.0, 10.0, 1), turn(10.0, 15.0, 2)], &[0, 1, 2]);
    live(&state, &three);
    handle(&state, "meetings.voice.join", &json!({ "id": ID, "speaker": 2, "with": 1 })).await.unwrap().unwrap();
    assert_eq!(who(&state), ["Locuteur 1", "Locuteur 2", "Locuteur 2"]);
    live(&state, &three);
    assert_eq!(who(&state), ["Locuteur 1", "Locuteur 2", "Locuteur 2"]);
    naming::name(&state, ID, &Who::Speaker(1), "Claire", false).unwrap();
    last(&state, &found(vec![turn(0.0, 5.0, 2), turn(5.0, 10.0, 0), turn(10.0, 15.0, 1)], &[1, 2, 0]));
    assert_eq!(who(&state), ["Locuteur 3", "Claire", "Claire"]);
}

/// « Cette phrase est de Claire » : seul ce passage change, même si Claire n’a pas d’autre voix.
#[tokio::test(flavor = "multi_thread")]
async fn one_passage_is_corrected_alone() {
    let (_dir, state) = state();
    meeting(&state, ID, 3);
    let one = found(vec![turn(0.0, 15.0, 0)], &[0]);
    live(&state, &one);
    naming::name(&state, ID, &Who::Speaker(0), "Paul", false).unwrap();
    let corrected = handle(&state, "meetings.passage.name", &json!({ "id": ID, "idx": 1, "name": "Claire" })).await.unwrap().unwrap();
    assert_eq!(corrected["speaker"], identity::ADDED);
    for _ in 0..2 {
        assert_eq!(who(&state), ["Paul", "Claire", "Paul"]);
        let speakers = naming::speakers(&state, ID).unwrap();
        assert_eq!((speakers["speakers"][0]["speechMs"].as_i64(), speakers["speakers"][1]["speechMs"].as_i64()), (Some(10_000), Some(5_000)));
        assert_eq!(speakers["passages"][1], json!([1, 5_000, identity::ADDED]));
        live(&state, &one);
    }
    last(&state, &one);
    last(&state, &one);
    assert_eq!(who(&state), ["Paul", "Claire", "Paul"]);
}

/// « Ce n’est pas Marie » : la voix enregistrée ne revient pas à la passe suivante.
#[test]
fn a_refused_voice_is_not_recognized_again() {
    let (_dir, state) = state();
    store::save_voice(&db(&state).unwrap(), &voice("v1", "Marie", axis(0))).unwrap();
    meeting(&state, ID, 2);
    let two = found(vec![turn(0.0, 5.0, 0), turn(5.0, 10.0, 1)], &[0, 1]);
    live(&state, &two);
    assert_eq!(who(&state), ["Marie", "Locuteur 2"]);
    name_speaker(&state, ID, 0, "", false).unwrap();
    live(&state, &two);
    assert_eq!(who(&state), ["Locuteur 1", "Locuteur 2"]);
    last(&state, &found(vec![turn(0.0, 5.0, 1), turn(5.0, 10.0, 0)], &[1, 0]));
    assert_eq!(who(&state), ["Locuteur 2", "Locuteur 1"]);
}

/// Garder une voix demande un oui ; donné trop tôt, il vaut dès que la voix est séparée. Le reste s’efface à la fin.
#[tokio::test(flavor = "multi_thread")]
async fn only_an_accepted_voice_outlives_the_meeting() {
    let (_dir, state) = state();
    meeting(&state, ID, 3);
    naming::name(&state, ID, &Who::Last, "Paul", true).unwrap();
    assert_eq!(naming::speakers(&state, ID).unwrap()["waiting"], 1);
    let three = found(vec![turn(0.0, 5.0, 0), turn(5.0, 10.0, 1), turn(10.0, 15.0, 2)], &[0, 1, 2]);
    live(&state, &three);
    naming::name(&state, ID, &Who::Speaker(1), "Claire", false).unwrap();
    // Sans `remember`, la commande ne garde rien.
    handle(&state, "meetings.speaker.rename", &json!({ "id": ID, "speaker": 0, "name": "Léa" })).await.unwrap().unwrap();
    live(&state, &three);
    assert_eq!(prints(&state, ID), 3, "pendant la réunion, les empreintes servent");
    last(&state, &three);
    assert_eq!((who(&state), prints(&state, ID)), (vec!["Léa".to_string(), "Claire".into(), "Paul".into()], 0));
    let kept: Vec<String> = store::voices(&db(&state).unwrap()).unwrap().into_iter().map(|voice| voice.name).collect();
    assert_eq!(kept, ["Paul"]);
}

/// Une réunion d’avant, à l’ancienne forme de la base : colonnes et marques en moins, empreintes gardées pour tous.
fn old_base(path: &Path) {
    let db = rusqlite::Connection::open(path).unwrap();
    crate::app_db::migrate(&db).unwrap();
    db.execute_batch("DROP TABLE meeting_marks; ALTER TABLE meetings DROP COLUMN drops_prints;").unwrap();
    db.execute("INSERT INTO meetings (id, title, created_at, source, status, duration_ms, diarized) VALUES (?1, 'Avant', '2026-11-20', 'record', 'ready', 15000, 1)", [ID]).unwrap();
    for at in 0..3i64 {
        db.execute("INSERT INTO meeting_segments (meeting, idx, start_ms, end_ms, text, speaker) VALUES (?1, ?2, ?3, ?4, 'Mots.', ?2)", rusqlite::params![ID, at, at * 5_000, (at + 1) * 5_000]).unwrap();
        let name = [Some("Paul"), Some("Claire"), None][at as usize];
        let voice = (at == 1).then_some("v-claire");
        db.execute(
            "INSERT INTO meeting_speakers (meeting, speaker, name, voice, embedding, speech_ms) VALUES (?1, ?2, ?3, ?4, ?5, 5000)",
            rusqlite::params![ID, at, name, voice, store::embedding_to_blob(&axis(at as usize))],
        )
        .unwrap();
    }
    store::save_voice(&db, &voice("v-claire", "Claire", axis(1))).unwrap();
}

/// Ce que la réunion garde, empreintes à part.
fn written(state: &AppState) -> Value {
    let mut meeting = get(state, ID).unwrap();
    meeting["progress"] = Value::Null;
    meeting
}

/// Les empreintes d’avant s’effacent une fois. Coupé au milieu, rien n’est fait et le démarrage suivant recommence. Noms,
/// textes et voix gardées restent, et les noms survivent à une nouvelle séparation qui renumérote.
#[tokio::test(flavor = "multi_thread")]
async fn old_prints_are_erased_once_and_names_survive_a_new_separation() {
    let (folder, first) = state();
    let path = folder.path().to_path_buf();
    let base = first.data_dir.join("alfred.sqlite");
    drop(first);
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", base.display()));
    }
    old_base(&base);
    let state = AppState::new(&path).unwrap();
    std::fs::create_dir_all(dir(&state, ID)).unwrap();
    let before = written(&state);
    assert_eq!(prints(&state, ID), 3);
    // Une coupure au milieu : l’écriture commence, puis la base s’arrête sans valider.
    {
        let cut = rusqlite::Connection::open(&base).unwrap();
        cut.execute_batch("BEGIN; UPDATE meeting_speakers SET embedding = NULL; UPDATE meetings SET drops_prints = 1;").unwrap();
    }
    // Et une vraie erreur au dernier pas : tout revient.
    db(&state).unwrap().execute_batch("CREATE TRIGGER stop BEFORE INSERT ON settings BEGIN SELECT RAISE(ABORT, 'coupure'); END;").unwrap();
    assert!(identity::erase_old_prints(&db(&state).unwrap()).is_err());
    assert_eq!(prints(&state, ID), 3, "rien à moitié");
    db(&state).unwrap().execute_batch("DROP TRIGGER stop;").unwrap();
    // Le démarrage suivant.
    assert_eq!(identity::erase_old_prints(&db(&state).unwrap()).unwrap(), Some(3));
    assert!(scrub::once(&state.app_db, &base).unwrap());
    assert_eq!(identity::erase_old_prints(&db(&state).unwrap()).unwrap(), None);
    assert_eq!((prints(&state, ID), written(&state)), (0, before));
    // Les octets ne restent ni dans la base ni dans son journal, sauf la voix gardée de Claire.
    let bytes: Vec<u8> = ["", "-wal", "-shm"].iter().filter_map(|suffix| std::fs::read(format!("{}{suffix}", base.display())).ok()).flatten().collect();
    let holds = |at: usize| { let blob = store::embedding_to_blob(&axis(at)); bytes.windows(blob.len()).any(|window| window == blob) };
    assert_eq!((holds(0), holds(1), holds(2)), (false, true, false));
    // Une nouvelle séparation renumérote : chacun retrouve son nom par ses moments, Claire garde sa voix.
    last(&state, &found(vec![turn(0.0, 5.1, 2), turn(5.1, 10.0, 0), turn(10.0, 15.0, 1)], &[1, 2, 0]));
    assert_eq!(who(&state), ["Paul", "Claire", "Locuteur 2"]);
    let claire = get(&state, ID).unwrap()["speakers"].as_array().unwrap().iter().find(|s| s["name"] == "Claire").unwrap().clone();
    assert_eq!((claire["voice"].as_str(), prints(&state, ID)), (Some("v-claire"), 0));
    // Un service distant ne rend pas d’empreinte : les noms suivent quand même.
    let distant = Diarization { turns: vec![turn(0.0, 5.0, 1), turn(5.0, 10.0, 2), turn(10.0, 15.0, 0)], ..Default::default() };
    last(&state, &distant);
    assert_eq!(who(&state), ["Paul", "Claire", "Locuteur 1"]);
}

/// La séparation d’avant avait mis Paul et Léa ensemble sous « Paul ». Refaite sans empreinte, elle les sépare : un seul
/// garde le nom.
#[test]
fn a_name_does_not_spread_to_another_voice_by_time_alone() {
    let (_dir, state) = state();
    meeting(&state, ID, 3);
    last(&state, &found(vec![turn(0.0, 15.0, 0)], &[0]));
    naming::name(&state, ID, &Who::Speaker(0), "Paul", false).unwrap();
    db(&state).unwrap().execute("DELETE FROM meeting_marks", []).unwrap();
    last(&state, &found(vec![turn(0.0, 10.0, 0), turn(10.0, 15.0, 1)], &[0, 1]));
    assert_eq!(who(&state), ["Paul", "Paul", "Locuteur 2"]);
}

/// « Oublier Paul » : sa voix, son extrait et ses empreintes dans toutes les réunions. Les autres et les noms restent.
#[tokio::test(flavor = "multi_thread")]
async fn forgetting_someone_erases_their_prints_everywhere_and_keeps_the_names() {
    let (_dir, state) = state();
    let other = "20261220-100000-bbbbbb";
    for id in [ID, other] {
        meeting(&state, id, 2);
        apply_diarization(&state, id, &found(vec![turn(0.0, 5.0, 0), turn(5.0, 10.0, 1)], &[0, 1]), Names::Fresh, true).unwrap();
        naming::name(&state, id, &Who::Speaker(1), "Claire", false).unwrap();
    }
    let kept = {
        let db = db(&state).unwrap();
        let voice = crate::meetings::remember_voice(&state, &db, ID, 0, "Paul", axis(0)).unwrap();
        store::set_speaker(&db, ID, 0, Some("Paul"), Some(&voice)).unwrap();
        // Dans l’autre réunion, il n’est nommé qu’à la main.
        store::set_speaker(&db, other, 0, Some("paul"), None).unwrap();
        voice
    };
    assert_eq!((prints(&state, ID), prints(&state, other)), (2, 2));
    handle(&state, "meetings.voices.forget", &json!({ "voice": kept })).await.unwrap().unwrap();
    assert_eq!((prints(&state, ID), prints(&state, other)), (1, 1));
    assert!(store::voices(&db(&state).unwrap()).unwrap().is_empty() && !voice_clip_path(&state, &kept).unwrap().exists());
    assert_eq!(who(&state), ["Paul", "Claire"]);
}

#[test]
fn a_voice_is_told_by_its_name_its_number_or_a_moment() {
    let speakers = [json!({ "speaker": 0, "name": "Claire" }), json!({ "speaker": 1, "name": "Locuteur 2" })];
    let parse = |text: &str| Who::parse(text, &speakers);
    for (text, who) in [("claire", Who::Speaker(0)), ("Locuteur 2", Who::Speaker(1)), ("2", Who::Speaker(1)), ("12:03", Who::At(723_000)), ("1:02:03", Who::At(3_723_000)), ("last", Who::Last), ("", Who::Last)] {
        assert_eq!(parse(text).unwrap(), who, "{text}");
    }
    assert!(parse("Boris").unwrap_err().message.contains("Claire, Locuteur 2"));
    assert!(parse("7").is_err());
}

/// Un refus et un nom ne laissent qu’une marque par voix : une longue réunion n’en accumule pas.
#[test]
fn renaming_does_not_pile_up_marks() {
    let (_dir, state) = state();
    meeting(&state, ID, 2);
    live(&state, &found(vec![turn(0.0, 5.0, 0), turn(5.0, 10.0, 1)], &[0, 1]));
    for name in ["Paul", "Pauline", "Paul"] {
        naming::name(&state, ID, &Who::Speaker(0), name, false).unwrap();
    }
    let marks = identity::marks(&db(&state).unwrap(), ID).unwrap();
    assert_eq!(marks.iter().map(|mark| (mark.kind, mark.name.as_deref())).collect::<Vec<_>>(), [(Kind::Voice, Some("Paul"))]);
}

/// Réécouter la phrase cliquée ; trop courte, ou d’une autre voix, c’est le plus long passage qui se joue.
#[test]
fn a_clicked_sentence_is_replayed_when_it_is_long_enough() {
    let (_dir, state) = state();
    std::fs::create_dir_all(dir(&state, ID)).unwrap();
    let mut writer = audio_file::create(&audio_path(&state, ID), 1).unwrap();
    for _ in 0..SAMPLE_RATE * 20 {
        writer.write_sample(audio_file::to_i16(0.1)).unwrap();
    }
    writer.finalize().unwrap();
    let db = db(&state).unwrap();
    store::create(&db, &store::NewMeeting { id: ID, title: "Point", source: "record", status: "ready", language: "fr", model: "essai" }).unwrap();
    for (from, to) in [(0, 5_000), (6_000, 8_000), (9_000, 10_000), (12_000, 19_000)] {
        store::add_segment(&db, ID, from, to, "Une phrase.").unwrap();
    }
    db.execute("UPDATE meeting_segments SET speaker = CASE WHEN start_ms = 12000 THEN 1 ELSE 0 END WHERE meeting = ?1", [ID]).unwrap();
    let played = |start| speaker_clip(&state, &db, ID, 0, start).map(|(from, to, _)| (from, to)).unwrap();
    assert_eq!((played(None), played(Some(6_000))), ((0, 5_000), (6_000, 8_000)));
    assert_eq!((played(Some(9_000)), played(Some(12_000))), ((0, 5_000), (0, 5_000)));
}

/// La voix à nommer est celle qui a le plus parlé, et une seule fois. Un nom ne se propose que s’il a une raison.
#[test]
fn a_voice_is_asked_with_a_name_only_for_a_reason() {
    let (_dir, state) = state();
    store::save_voice(&db(&state).unwrap(), &voice("v1", "Marie", axis(0))).unwrap();
    meeting(&state, ID, 5);
    assert_eq!(asking::unknown(&state, ID, &[]).unwrap(), None, "aucune voix séparée");
    // Trop loin de Marie pour la reconnaître seul, assez près pour le demander.
    let near = Diarization { turns: vec![turn(0.0, 5.0, 1), turn(5.0, 20.0, 0), turn(20.0, 25.0, 2)], embeddings: vec![vec![0.55, 0.835, 0.0, 0.0], axis(2), axis(3)], ..Default::default() };
    live(&state, &near);
    let guess = |asked: &[identity::Moment]| asking::unknown(&state, ID, asked).unwrap().map(|unknown| (unknown.at, unknown.guess.map(|guess| (guess.name, guess.why))));
    let (at, proposed) = guess(&[]).unwrap();
    assert_eq!(proposed, Some(("Marie".into(), Why::Sounds)));
    // Déjà demandée ; les autres ont trop peu parlé.
    assert_eq!(guess(&[at]), None);
    // « Ce n’est pas Marie » : elle ne se propose plus.
    asking::refuse(&state, ID, at, "v1").unwrap();
    assert_eq!(guess(&[]), Some((at, None)));
}

/// « Tu confirmes, Paul ? », puis une voix sans nom répond : c’est sans doute Paul.
#[test]
fn the_person_who_was_just_called_is_proposed() {
    let (_dir, state) = state();
    meeting(&state, ID, 4);
    live(&state, &found(vec![turn(0.0, 10.0, 0), turn(10.0, 20.0, 1)], &[0, 1]));
    let say = |idx: i64, text: &str| db(&state).unwrap().execute("UPDATE meeting_segments SET text = ?2 WHERE meeting = ?1 AND idx = ?3", rusqlite::params![ID, text, idx]).unwrap();
    assert_eq!(say(1, "On garde le budget. Tu confirmes, Paul ?"), 1);
    let first = asking::unknown(&state, ID, &[]).unwrap().unwrap();
    assert_eq!((first.number, first.guess), (1, None));
    let called = || asking::unknown(&state, ID, &[first.at]).unwrap().unwrap().guess.map(|guess| (guess.name, guess.why));
    assert_eq!(called(), Some(("Paul".into(), Why::Called { by: None, at: 5_000 })));
    asking::give(&state, ID, first.at, "Claire Fournier").unwrap();
    assert_eq!(called(), Some(("Paul".into(), Why::Called { by: Some("Claire Fournier".into()), at: 5_000 })));
}

/// Une voix qui répond à deux noms différents : Alfred n’en choisit aucun.
#[test]
fn a_voice_called_by_two_names_is_asked_without_a_name() {
    let (_dir, state) = state();
    meeting(&state, ID, 4);
    live(&state, &found(vec![turn(0.0, 5.0, 0), turn(5.0, 10.0, 1), turn(10.0, 15.0, 0), turn(15.0, 20.0, 1)], &[0, 1]));
    for (idx, text) in [(0, "Tu confirmes, Sophie ?"), (2, "Tu confirmes, Julie ?")] {
        db(&state).unwrap().execute("UPDATE meeting_segments SET text = ?2 WHERE meeting = ?1 AND idx = ?3", rusqlite::params![ID, text, idx]).unwrap();
    }
    let first = asking::unknown(&state, ID, &[]).unwrap().unwrap();
    let second = asking::unknown(&state, ID, &[first.at]).unwrap().unwrap();
    assert_eq!((second.number, second.guess), (2, None));
}

/// Le nom donné par la question s’annule ; la voix ne se garde qu’après, si elle porte encore ce nom.
#[test]
fn a_name_given_near_the_clock_is_kept_only_when_it_is_asked() {
    let (_dir, state) = state();
    meeting(&state, ID, 4);
    let two = found(vec![turn(0.0, 10.0, 0), turn(10.0, 20.0, 1)], &[0, 1]);
    live(&state, &two);
    let at = asking::unknown(&state, ID, &[]).unwrap().unwrap().at;
    asking::give(&state, ID, at, "Paul").unwrap();
    assert_eq!(asking::name_at(&state, ID, at).unwrap().as_deref(), Some("Paul"));
    assert!(!asking::is_kept(&state, "Paul").unwrap());
    naming::undo(&state, ID).unwrap();
    assert_eq!(asking::name_at(&state, ID, at).unwrap(), None);
    asking::give(&state, ID, at, "Julie").unwrap();
    assert!(asking::keep(&state, ID, at, "Paul").is_err(), "la voix porte un autre nom");
    assert!(!asking::is_kept(&state, "Paul").unwrap() && !asking::is_kept(&state, "Julie").unwrap());
    let same = asking::moment_of(&state, ID, "julie").unwrap().unwrap();
    asking::keep(&state, ID, same, "Julie").unwrap();
    assert!(asking::is_kept(&state, "Julie").unwrap());
}

/// Un oui dit avant que la voix soit séparée : elle se garde dès qu’elle l’est.
#[test]
fn a_yes_said_too_early_keeps_the_voice_later() {
    let (_dir, state) = state();
    meeting(&state, ID, 2);
    naming::name(&state, ID, &Who::Last, "Paul", false).unwrap();
    let at = asking::moment_of(&state, ID, "Paul").unwrap().unwrap();
    identity::remember_moment(&db(&state).unwrap(), ID, at, "Paul").unwrap();
    assert_eq!(identity::marks(&db(&state).unwrap(), ID).unwrap().len(), 1);
    let two = found(vec![turn(0.0, 5.0, 0), turn(5.0, 10.0, 1)], &[0, 1]);
    live(&state, &two);
    last(&state, &two);
    assert!(asking::is_kept(&state, "Paul").unwrap());
}
