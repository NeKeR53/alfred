//! Un tour s’annonce une seule fois (AP-161) : le cœur, qui a reçu la réponse d’une demande de la pastille, et la
//! coquille (`pill.report`), qui voit finir un tour que l’utilisateur ne regarde pas, peuvent raconter le même.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::subject::Reminder;
use super::{handle, now_ms, pill, send, speak_reply, Phase, Pill, AGENT_REQUEST};
use crate::kernel::state::AppState;
use crate::voice::elsewhere::tests::{pretend, ONE};
use crate::voice::reply::speak_turn;

/// Répond à la demande de la pastille comme la coquille. Le banc des tests est partagé : seule la sienne est prise.
async fn shell(state: &Arc<AppState>, conversation: &str, reply: Value) {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(10) {
        if let Some(request) = state.waiting_ui(AGENT_REQUEST).into_iter().find(|request| request["conversation"] == conversation) {
            state.resolve_ui(request["requestId"].as_str().unwrap(), Ok(reply)).unwrap();
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("aucune demande pour {conversation}");
}

fn news(conversation: &str) -> Vec<String> {
    pill().news().into_iter().filter(|report| report.conversation == conversation).map(|report| report.stamp.id.clone()).collect()
}

/// Le cas relevé : sa réponse à une question part à l’agent, il tape un message pendant le tour, une seule réponse.
async fn pill_request(state: &Arc<AppState>, conversation: &str, turn: &str, text: &str) {
    let said = super::questions::Said { words: Some("Oui".into()), mockup: None };
    let sent = send(state, u64::MAX, Some(conversation.into()), "Oui".into(), None, vec![], said);
    let reply = json!({ "conversation": conversation, "status": "done", "text": text, "turn": turn, "startedAt": now_ms() });
    tokio::join!(sent, shell(state, conversation, reply));
}

async fn shell_report(state: &Arc<AppState>, conversation: &str, turn: &str, text: &str) -> Value {
    let args = json!({ "conversation": conversation, "text": text, "turn": turn, "since": 0, "asked": "Et le reste ?" });
    handle(state, "pill.report", &args).await.unwrap().unwrap()
}

const LONG: &str = "J’ai relu les deux demandes. La première est réglée depuis ce matin, la seconde attend la réponse du service. Je relance demain à neuf heures, puis je vous dis ce qu’il en est. Rien d’autre ne bloque pour le moment, et le dossier reste à jour. Le détail est dans le fil.";

#[tokio::test(flavor = "multi_thread")]
async fn one_turn_is_announced_once_in_either_order() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    pill_request(&state, "ap161-a", "787b", LONG).await;
    shell_report(&state, "ap161-a", "787b", LONG).await;
    assert_eq!(news("ap161-a").len(), 1, "le cœur puis la coquille");
    shell_report(&state, "ap161-b", "787b", LONG).await;
    pill_request(&state, "ap161-b", "787b", LONG).await;
    assert_eq!(news("ap161-b").len(), 1, "la coquille puis le cœur");
}

/// Un tour fini par une question n’a pas de nouvelle : sa ligne est celle de la question. L’expression prenait deux fois
/// la pastille : Alfred s’attendait lui-même, et plus aucun agent ni passage n’avançait (29 décembre 2026, AP-184).
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_that_ends_with_a_question_never_blocks_the_pill() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let args = json!({
        "conversation": "ap184", "turn": "q1", "since": 0, "asks": true, "text": "Je range le dossier ?",
        "written": "Trois fichiers sont vides.\n\nJe range le dossier ?",
    });
    let answer = tokio::time::timeout(Duration::from_secs(20), handle(&state, "pill.report", &args)).await.expect("Alfred s’attend lui-même").unwrap().unwrap();
    let asked = pill().asked_line("ap184");
    assert!(asked.is_some() && answer["news"].as_str() == asked.as_deref(), "{answer}");
}

fn about(subject: &str, request: Option<&str>) -> Option<Reminder> {
    let mut reminder = Reminder::of(subject);
    reminder.request = request.map(str::to_string);
    Some(reminder)
}

/// La barre, la pile, la grande vue et la cloche, pour une seule annonce.
fn shown_once(pill: &mut Pill) {
    pill.next_report();
    let Phase::Report { report } = &pill.phase else { panic!("{:?}", pill.phase) };
    assert!(report.members.is_empty(), "jamais « 2 nouvelles » : {:?}", report.title);
    assert!(pill.reports.is_empty() && pill.unread.is_empty());
    assert_eq!((pill.news().len(), pill.contents.len()), (1, 1));
}

/// Deux demandes de la pastille et la coquille, pour le même tour, dans tous les ordres.
#[test]
fn the_shell_and_two_requests_tell_one_turn_once() {
    for shell_first in [0, 1, 2] {
        let mut pill = Pill::default();
        let mut ids = Vec::new();
        let mut step = 0;
        for request in [1_u64, 2] {
            if step == shell_first {
                assert!(pill.worked(Some("787b"), "fil", LONG, 0, false, false, None, about("Relance", Some("Et le reste ?"))));
                ids.push(pill.news_line("fil", Some("787b")));
                step += 1;
            }
            pill.answered(request, Some("787b"), "fil", None, LONG, now_ms(), about("Relance", None));
            ids.push(pill.news_line("fil", Some("787b")));
            step += 1;
        }
        if step == shell_first {
            assert!(pill.worked(Some("787b"), "fil", LONG, 0, false, false, None, about("Relance", Some("Et le reste ?"))));
            ids.push(pill.news_line("fil", Some("787b")));
        }
        assert!(ids[0].is_some() && ids.iter().all(|id| *id == ids[0]), "une seule ligne de cloche : {ids:?}");
        let news = pill.news();
        assert!(news[0].wanted, "attendue : {shell_first}");
        assert_eq!(news[0].reminder.as_ref().and_then(|reminder| reminder.request.as_deref()), Some("Et le reste ?"));
        shown_once(&mut pill);
    }
}

/// La demande est en cours quand la coquille raconte le tour : sa réponse ne s’ajoute pas, la pastille ne réfléchit plus.
#[test]
fn a_waiting_pill_shows_the_shell_report_once() {
    let mut pill = Pill { phase: Phase::Thinking, ..Pill::default() };
    let generation = pill.generation;
    pill.worked(Some("787b"), "fil", "C’est fait.", 0, false, false, None, None);
    pill.answered(generation, Some("787b"), "fil", None, "C’est fait.", now_ms(), None);
    assert!(pill.phase == Phase::Closed, "ni réponse en plus, ni réflexion : {:?}", pill.phase);
    assert!(pill.next_report() && pill.news().len() == 1 && pill.reports.is_empty());
    // Dans l’autre ordre, la barre répond et la coquille n’ajoute rien.
    let mut pill = Pill { phase: Phase::Thinking, ..Pill::default() };
    pill.answered(generation, Some("787b"), "fil", None, "C’est fait.", now_ms(), None);
    assert!(pill.worked(Some("787b"), "fil", "C’est fait.", 0, false, false, None, None), "l’app ne le répète pas");
    assert!(matches!(pill.phase, Phase::Reply { .. }) && !pill.next_report() && pill.news().is_empty(), "{:?}", pill.phase);
}

#[test]
fn two_turns_are_two_announcements_and_a_call_without_turn_keeps_its_behaviour() {
    let mut pill = Pill::default();
    pill.worked(Some("un"), "fil", LONG, 0, false, false, None, about("Relance", None));
    pill.next_report();
    // Même texte, même sujet, un autre tour.
    pill.answered(9, Some("deux"), "fil", None, LONG, now_ms(), about("Relance", None));
    assert_eq!((pill.news().len(), pill.contents.len()), (2, 2));
    assert_ne!(pill.news_line("fil", Some("un")), pill.news_line("fil", Some("deux")));
    // Le même identifiant dans une autre conversation est un autre tour.
    pill.worked(Some("un"), "autre", LONG, 0, false, false, None, None);
    assert_eq!(pill.news().len(), 3);
    let mut pill = Pill::default();
    pill.worked(None, "fil", LONG, 0, false, false, None, None);
    pill.next_report();
    pill.worked(None, "fil", LONG, 0, false, false, None, None);
    assert_eq!(pill.news().len(), 2);
}

#[test]
fn a_failure_and_a_question_show_once_per_turn() {
    for pill_first in [true, false] {
        let mut pill = Pill { phase: Phase::Thinking, ..Pill::default() };
        let generation = pill.generation;
        let shell = |pill: &mut Pill| assert!(pill.worked(Some("t"), "fil", "Le CLI s’est arrêté.", 0, false, true, None, None));
        if !pill_first {
            shell(&mut pill);
        }
        pill.broke(generation, Some("t"), "fil", "Le CLI s’est arrêté.");
        if pill_first {
            shell(&mut pill);
        }
        pill.next_report();
        let failed = usize::from(matches!(pill.phase, Phase::Failed { .. })) + pill.news().len();
        assert_eq!(failed, 1, "{pill_first} : {:?}", pill.phase);

        let mut pill = Pill::default();
        let question = "Trois mails triés. Je supprime les pubs ?";
        for turn in 0..2 {
            if (turn == 0) == pill_first {
                pill.answered(9, Some("q"), "fil", None, question, now_ms(), None);
            } else {
                assert!(pill.worked(Some("q"), "fil", question, 0, false, false, None, None));
            }
        }
        assert_eq!((pill.queue.len(), pill.news().len()), (1, 0), "{pill_first}");
    }
}

/// La voix : la demande de la pastille et la fin de tour de la coquille ne disent pas deux fois la même réponse.
#[tokio::test(flavor = "multi_thread")]
async fn one_turn_is_said_once_in_either_order() {
    let _one = ONE.lock().await;
    pretend(false, false);
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let heard = crate::voice::use_mute_voice().await;
    let reply = |said: &str| format!("Voici.\n\n<say>{said}</say>");
    let shell = |conversation: &str, turn: &str, said: &str| {
        json!({ "conversation": conversation, "turn": turn, "text": reply(said), "since": now_ms(), "origin": "voice" })
    };
    speak_turn(&state, &shell("ap161-voix", "a", "Premier.")).await.unwrap();
    speak_reply(&state, 0, "ap161-voix", &reply("Premier."), now_ms(), false, false, None, Some("a")).await;
    speak_reply(&state, 0, "ap161-voix", &reply("Deuxième."), now_ms(), false, false, None, Some("b")).await;
    speak_turn(&state, &shell("ap161-voix", "b", "Deuxième.")).await.unwrap();
    crate::voice::drop_voice().await;
    assert_eq!(heard(), ["Premier.", "Deuxième."]);
}
