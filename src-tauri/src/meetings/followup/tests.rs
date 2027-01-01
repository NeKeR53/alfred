//! La suite d’une réunion (AP-147), avec une fausse interface qui répond à la place du modèle : phrases inventées, aucun
//! modèle réel.

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::*;
use crate::meetings::kept_followup::set_titled;

/// Une fausse interface : garde chaque demande, et y répond par `answer`.
struct Shell {
    asked: Arc<Mutex<Vec<Value>>>,
    _task: tokio::task::JoinHandle<()>,
}

impl Shell {
    fn new(state: &Arc<AppState>, event: &'static str, answer: impl Fn(&Value) -> Result<Value, String> + Send + 'static) -> Self {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (kept, ui) = (asked.clone(), state.clone());
        let mut events = state.events.subscribe();
        let task = tokio::spawn(async move {
            while let Ok(found) = events.recv().await {
                if found.name != event {
                    continue;
                }
                kept.lock().unwrap().push(found.payload.clone());
                let id = found.payload["requestId"].as_str().unwrap().to_string();
                let _ = ui.resolve_ui(&id, answer(&found.payload));
            }
        });
        Self { asked, _task: task }
    }

    fn asked(&self) -> Vec<Value> {
        self.asked.lock().unwrap().clone()
    }
}

fn state() -> (tempfile::TempDir, Arc<AppState>) {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(dir.path()).unwrap();
    (dir, state)
}

const ID: &str = "20261226-100000-abcdef";

fn meeting(state: &AppState, id: &str, title: &str, lines: &[&str]) {
    let db = db(state).unwrap();
    store::create(&db, &store::NewMeeting { id, title, source: "record", status: "ready", language: "fr", model: "large-v3-turbo" }).unwrap();
    for (rank, line) in lines.iter().enumerate() {
        let start = rank as u64 * 10_000;
        store::add_segment(&db, id, start, start + 8_000, line).unwrap();
    }
    store::set_duration(&db, id, lines.len() as u64 * 10_000).unwrap();
}

const TRIP: [&str; 4] = [
    "Alors, pour Lyon, on part jeudi matin avec le train de huit heures, d’accord ?",
    "Oui, et je dois rappeler le notaire avant mercredi, sans faute cette fois.",
    "Tu m’envoies le devis de mars quand tu as un moment ?",
    "On verra, il faudrait déjà vérifier le prix avant de décider quoi que ce soit.",
];

fn suggested(text: &str, tag: &str, at: &str, sure: bool, outward: bool) -> Value {
    json!({ "text": text, "detail": "", "tag": tag, "at": at, "sure": sure, "outward": outward })
}

fn answered(proposals: Vec<Value>) -> Value {
    json!({
        "title": "Voyage à Lyon", "summary": "Vous partez jeudi matin à Lyon.", "decisions": ["Départ jeudi matin."],
        "actions": [{ "owner": "Camille", "task": "Réserver l’hôtel", "due": "" }], "proposals": proposals,
    })
}

fn trip() -> Value {
    answered(vec![
        suggested("Mettre le train dans l’agenda", "train", "00:00", true, false),
        suggested("Vérifier le prix du devis", "devis", "00:30", true, false),
        suggested("Ajouter à vos tâches : appeler le notaire", "notaire", "59:59", true, false),
        suggested("Envoyer le devis à Camille", "mail", "00:20", true, false),
    ])
}

async fn analysed(state: &Arc<AppState>) -> Value {
    mark_pending(state, ID);
    run(state.clone(), ID.into()).await;
    super::super::library::get(state, ID).unwrap()
}

fn memory_notes(state: &AppState) -> Vec<String> {
    let folder = state.data_dir.join("Memoire");
    let notes = crate::memory::files::markdown_files(&folder).into_iter().filter(|file| file.ends_with("/note.md"));
    notes.map(|file| std::fs::read_to_string(folder.join(file)).unwrap()).collect()
}

/// Titre, compte rendu, propositions et mémoire. Une heure absente de la transcription : pas d’heure. « Envoyer » n’est
/// jamais coché, même si le modèle le dit sûr et sans sortie.
#[tokio::test(flavor = "multi_thread")]
async fn the_end_of_a_meeting_gives_a_title_a_summary_proposals_and_a_memory() {
    let (_dir, state) = state();
    meeting(&state, ID, "Réunion 26 décembre", &TRIP);
    let shell = Shell::new(&state, ANALYZE, |_| Ok(trip()));
    let got = analysed(&state).await;
    assert_eq!((got["title"].as_str(), got["followup"].as_str()), (Some("Voyage à Lyon"), Some("ready")));
    assert_eq!(got["summary"]["decisions"], json!(["Départ jeudi matin."]));
    let proposals: Vec<Proposal> = serde_json::from_value(got["proposals"].clone()).unwrap();
    assert_eq!(proposals.iter().map(|p| p.at).collect::<Vec<_>>(), [Some(0), Some(30_000), None, Some(20_000)]);
    assert_eq!(proposals.iter().map(Proposal::checked).collect::<Vec<_>>(), [true, true, true, false]);
    let asked = shell.asked();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0]["module"], "reunions");
    let instruction = asked[0]["request"]["instruction"].as_str().unwrap();
    assert!(instruction.contains("DONNÉES") && instruction.contains("en français"), "{instruction}");
    let notes = memory_notes(&state);
    assert_eq!(notes.len(), 1);
    assert!(notes[0].contains("Voyage à Lyon") && notes[0].contains("- [action] Camille : Réserver l’hôtel"), "{}", notes[0]);
    assert!(!notes[0].contains("train de huit heures"), "pas la transcription : {}", notes[0]);

    // Redemandée : la mémoire se met à jour, sans doublon. Réunion effacée : l’entrée part avec elle.
    analysed(&state).await;
    assert_eq!(memory_notes(&state).len(), 1);
    super::super::library::delete(&state, ID).unwrap();
    assert!(memory_notes(&state).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_title_and_a_summary_written_by_the_user_stay() {
    let (_dir, state) = state();
    meeting(&state, ID, "Mon voyage", &TRIP);
    let mine = json!({ "summary": "Le mien.", "decisions": [], "actions": [] });
    set_titled(&db(&state).unwrap(), ID).unwrap();
    store::set_summary(&db(&state).unwrap(), ID, &mine).unwrap();
    let _shell = Shell::new(&state, ANALYZE, |_| Ok(trip()));
    let got = analysed(&state).await;
    assert_eq!((got["title"].as_str(), &got["summary"]), (Some("Mon voyage"), &mine));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_few_words_are_not_analysed() {
    let (_dir, state) = state();
    meeting(&state, ID, "Essai", &["Un, deux, trois."]);
    let shell = Shell::new(&state, ANALYZE, |_| Ok(trip()));
    let got = analysed(&state).await;
    assert_eq!((got["followup"].as_str(), &got["proposals"]), (Some("ready"), &json!([])));
    assert!(shell.asked().is_empty());
}

/// Rien à proposer : aucune carte, et la mémoire garde quand même le point.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_to_propose_makes_no_card_but_is_remembered() {
    let (_dir, state) = state();
    meeting(&state, ID, "Point", &TRIP);
    let _model = Shell::new(&state, ANALYZE, |_| Ok(answered(Vec::new())));
    let got = analysed(&state).await;
    assert_eq!((got["followup"].as_str(), &got["proposals"]), (Some("ready"), &json!([])));
    assert!(card(&state, ID).is_none() && waiting(&state).is_empty());
    let notes = memory_notes(&state);
    assert!(notes.len() == 1 && notes[0].contains("Vous partez jeudi matin à Lyon."), "{notes:?}");
}

/// Modèle en panne ou réponse cassée : la réunion reste entière, une entrée courte en mémoire, et elle se redemande.
#[tokio::test(flavor = "multi_thread")]
async fn a_broken_answer_loses_nothing() {
    for broken in [Err("Le modèle n’a pas répondu à temps.".to_string()), Ok(json!({ "title": "Voyage" }))] {
        let (_dir, state) = state();
        meeting(&state, ID, "Réunion 26 décembre", &TRIP);
        let _shell = Shell::new(&state, ANALYZE, move |_| broken.clone());
        let got = analysed(&state).await;
        assert_eq!((got["followup"].as_str(), got["title"].as_str()), (Some("failed"), Some("Réunion 26 décembre")));
        assert_eq!(got["segments"].as_array().unwrap().len(), 4);
        assert!(got["summary"].is_null());
        let notes = memory_notes(&state);
        assert!(notes.len() == 1 && notes[0].contains("Durée : 1 min."), "{notes:?}");
    }
}

/// Fermé pendant l’analyse : elle reprend une fois ; à la troisième, elle est en panne sans nouvel appel.
#[tokio::test(flavor = "multi_thread")]
async fn an_interrupted_analysis_resumes_once() {
    let (_dir, state) = state();
    meeting(&state, ID, "Point", &TRIP);
    let shell = Shell::new(&state, ANALYZE, |_| Ok(trip()));
    mark_pending(&state, ID);
    let cut = |tries: u32| {
        let db = db(&state).unwrap();
        save(&db, ID, &Followup { tries, ..Followup::default() }).unwrap();
    };
    cut(1);
    run(state.clone(), ID.into()).await;
    run(state.clone(), ID.into()).await;
    assert_eq!(shell.asked().len(), 1);
    cut(TRIES);
    run(state.clone(), ID.into()).await;
    assert_eq!(shell.asked().len(), 1);
    assert_eq!(super::super::library::get(&state, ID).unwrap()["followup"], "failed");
}

/// Une heure de parole : deux parties et une fusion, cinq propositions au plus.
#[tokio::test(flavor = "multi_thread")]
async fn a_long_meeting_is_read_in_parts_then_merged() {
    let (_dir, state) = state();
    let line = "Nous parlons longuement du budget et de ce qu’il reste à faire avant la fin du trimestre qui vient.";
    meeting(&state, ID, "Long", &[line; 1_000]);
    let shell = Shell::new(&state, ANALYZE, |_| Ok(answered((0..9).map(|n| suggested(&format!("Faire {n}"), "x", "00:00", true, false)).collect())));
    let got = analysed(&state).await;
    assert_eq!(got["proposals"].as_array().unwrap().len(), MAX_PROPOSALS);
    let asked = shell.asked();
    assert_eq!(asked.len(), 3);
    assert!(asked.iter().all(|one| one["request"]["context"].as_str().unwrap().chars().count() <= PART_CHARS));
}

#[test]
fn checked_proposals_leave_once() {
    let mut proposals: Vec<Proposal> = proposals(&serde_json::from_value(trip()).unwrap(), &[]);
    let checked = ["p1".to_string(), "p2".to_string()];
    assert_eq!(plan(&mut proposals, &checked).len(), 2);
    assert!(plan(&mut proposals, &checked).is_empty());
    let states: Vec<Step> = proposals.iter().map(|p| p.state).collect();
    assert_eq!(states, [Step::Accepted, Step::Accepted, Step::Dismissed, Step::Dismissed]);
}

#[test]
fn what_leaves_alfred_is_recognised_in_the_five_languages() {
    for text in ["Supprimer tous les mails", "Réserver l’hôtel", "Send the quote", "Zug buchen", "Publicar la nota", "Comprare il biglietto"] {
        assert!(goes_out(text), "{text}");
    }
    for text in ["Préparer un mail à Camille", "Vérifier le prix du devis", "Mettre le train dans l’agenda"] {
        assert!(!goes_out(text), "{text}");
    }
}

/// Deux clics : un seul message à Alfred, avec les trois demandes et leur passage. Sans modèle d’aiguillage, rien ne
/// part à un autre agent.
#[tokio::test(flavor = "multi_thread")]
async fn three_checked_actions_reach_alfred_in_one_message() {
    let (_dir, state) = state();
    meeting(&state, ID, "Point", &TRIP);
    let _model = Shell::new(&state, ANALYZE, |_| Ok(trip()));
    analysed(&state).await;
    let shell = Shell::new(&state, crate::pill::AGENT_REQUEST, |_| Ok(json!({ "status": "done", "text": "", "conversation": "pastille-essai" })));
    let checked: Vec<String> = ["p1", "p2", "p3"].map(String::from).to_vec();
    let first = crate::meetings::suite::accept(&state, ID.into(), checked.clone()).await.unwrap();
    let second = crate::meetings::suite::accept(&state, ID.into(), checked).await.unwrap();
    assert_eq!((first["launched"].as_u64(), second["launched"].as_u64()), (Some(3), Some(0)));
    let done = || {
        let proposals: Vec<Proposal> = serde_json::from_value(super::super::library::get(&state, ID).unwrap()["proposals"].clone()).unwrap();
        proposals.iter().map(|p| p.state).collect::<Vec<_>>() == [Step::Done, Step::Done, Step::Done, Step::Dismissed]
    };
    for _ in 0..500 {
        if done() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(done());
    let asked = shell.asked();
    assert_eq!(asked.len(), 1, "{asked:?}");
    let text = asked[0]["text"].as_str().unwrap();
    assert!(text.contains("Mettre le train") && text.contains("appeler le notaire") && !text.contains("Envoyer le devis"), "{text}");
    let contexts = asked[0]["contexts"].to_string();
    assert!(contexts.contains("train de huit heures"), "{contexts}");
}

/// La carte : comptée une fois, gardée au redémarrage ; la croix écarte tout, pour de bon.
#[tokio::test(flavor = "multi_thread")]
async fn the_card_waits_comes_back_and_closes_for_good() {
    let (_dir, state) = state();
    meeting(&state, ID, "Point", &TRIP);
    let _model = Shell::new(&state, ANALYZE, |_| Ok(trip()));
    analysed(&state).await;
    let view = card(&state, ID).unwrap();
    assert_eq!(view.rows.iter().map(|row| row.checked).collect::<Vec<_>>(), [true, true, true, false]);
    assert!(view.rows.iter().filter(|row| row.time.is_some()).all(|row| (2..=6).contains(&row.lines.len())));
    assert_eq!(waiting(&state), [ID]);
    crate::meetings::suite::accept(&state, ID.into(), Vec::new()).await.unwrap();
    assert!(card(&state, ID).is_none() && waiting(&state).is_empty());
    let got = super::super::library::get(&state, ID).unwrap();
    let proposals: Vec<Proposal> = serde_json::from_value(got["proposals"].clone()).unwrap();
    assert!(proposals.iter().all(|p| p.state == Step::Dismissed));
}

/// Deux agents sûrs et une action sans : chacun reçoit la sienne, Alfred la dernière, une fois chacun.
#[tokio::test(flavor = "multi_thread")]
async fn two_sure_agents_and_alfred_each_get_their_own_actions() {
    let (_dir, state) = state();
    meeting(&state, ID, "Point", &TRIP);
    let _model = Shell::new(&state, ANALYZE, |_| Ok(trip()));
    analysed(&state).await;
    let shell = Shell::new(&state, crate::pill::AGENT_REQUEST, |asked| Ok(json!({ "status": "done", "text": "", "conversation": asked["conversation"] })));
    let picked = take(&state, ID, &["p1", "p2", "p3"].map(String::from)).unwrap();
    let router = |_: Arc<AppState>, text: String| async move {
        let to = |id: &str| Some(crate::ai::learned::pastille::Target { id: id.into(), name: id.into() });
        let target = if text.contains("agenda") { to("agenda") } else if text.contains("devis") { to("devis") } else { None };
        crate::ai::learned::pastille::Routed { request: uuid::Uuid::new_v4().to_string(), target, follows: false }
    };
    super::super::suite::dispatch(state.clone(), ID.into(), picked, router).await;
    for _ in 0..500 {
        if shell.asked().len() == 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let asked = shell.asked();
    let got: Vec<(String, String)> = asked.iter().map(|a| (a["conversation"].as_str().unwrap_or_default().to_string(), a["text"].as_str().unwrap_or_default().to_string())).collect();
    assert_eq!(got.len(), 3, "{got:?}");
    let of = |needle: &str| got.iter().filter(|(_, text)| text.contains(needle)).map(|(to, _)| to.as_str()).collect::<Vec<_>>();
    assert_eq!(of("agenda"), ["agent:agenda"], "{got:?}");
    assert_eq!(of("devis"), ["agent:devis"], "{got:?}");
    assert!(matches!(of("notaire").as_slice(), [to] if !to.starts_with("agent:")), "{got:?}");
}

#[test]
fn the_kept_voice_is_found_by_the_shown_name_in_any_order() {
    for (name, user) in [("Camille", "Camille Martin"), ("Camille", "MARTIN Camille (EXT)"), ("Camille Martin", "MARTIN Camille"), ("Moi", ""), ("Hélène", "helene petit")] {
        assert!(crate::meetings::api::is_user(name, user), "{name} / {user}");
    }
    for (name, user) in [("Paul", "Camille Martin"), ("Camille Petit", "Camille Martin"), ("", "Camille Martin"), ("Camille", "")] {
        assert!(!crate::meetings::api::is_user(name, user), "{name} / {user}");
    }
}
