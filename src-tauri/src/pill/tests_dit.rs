//! Ce qui se dit s’écrit (AP-153) : le journal des phrases dites et la trace du fil d’Alfred, avec un faux moteur de
//! voix. Rien n’est joué.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::speak_reply;
use crate::state::AppState;
use crate::voice::elsewhere::tests::{pretend, ONE};
use crate::voice::reply::{replay, speak_turn};
use crate::voice::said;

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn traces(state: &AppState) -> Vec<Value> {
    crate::agent_traces::list(state, 10).unwrap().into_iter().filter(|trace| trace["kind"] == "spoken").collect()
}

/// L’écriture se fait à part de la voix : attend que le journal ait `lines` lignes, puis que la trace suive.
async fn journal(state: &AppState, conversation: &str, lines: usize) -> Vec<Value> {
    for _ in 0..200 {
        if said::list(state, conversation).unwrap().len() >= lines {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep(Duration::from_millis(150)).await;
    said::list(state, conversation).unwrap()
}

async fn end_of_turn(state: &Arc<AppState>, conversation: &str, text: &str, question: Option<&str>) {
    let args = json!({ "conversation": conversation, "text": text, "since": now(), "origin": "voice", "question": question });
    speak_turn(state, &args).await.unwrap();
}

/// Deux demandes vocales confiées à un agent pendant sa mission : la seconde porte la réponse des deux. La phrase est
/// dite une fois, et le fil d’Alfred l’écrit mot pour mot.
#[tokio::test(flavor = "multi_thread")]
async fn a_routed_agent_answer_is_written_as_it_is_heard() {
    let _one = ONE.lock().await;
    pretend(false, false);
    let (state, _dir) = crate::clients::testing::test_state();
    assert!(traces(&state).is_empty());
    let heard = crate::voice::use_mute_voice().await;
    let conversation = "agent:t3";
    let reply = "<!-- sujet : Fichiers | Vous avez demandé de ranger. -->\nVoici.\n\n<say>J’ai rangé les deux fichiers.</say>\n\n```alfred-report\n{\"status\":\"done\"}\n```";
    // La première demande a été reprise par la seconde : elle revient sans texte et ne dit rien.
    speak_reply(&state, 0, conversation, "", now(), false, false, Some("T3 Code"), None).await;
    speak_reply(&state, 0, conversation, reply, now(), false, false, Some("T3 Code"), None).await;
    let lines = journal(&state, conversation, 1).await;
    crate::voice::drop_voice().await;

    let phrase = "T3 Code : J’ai rangé les deux fichiers.";
    assert_eq!(heard(), [phrase]);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!((&lines[0]["phrase"], &lines[0]["agent"]), (&json!(phrase), &json!("t3")));
    let traces = traces(&state);
    assert_eq!(traces.len(), 1, "{traces:?}");
    assert_eq!((&traces[0]["text"], &traces[0]["from"], &traces[0]["to"]), (&json!(phrase), &json!("t3"), &json!("user")));
}

/// Dans le fil d’Alfred, la phrase marquée est déjà écrite ; une question ajoutée ne l’est pas. Une réécoute n’écrit rien.
#[tokio::test(flavor = "multi_thread")]
async fn a_trace_is_left_only_for_what_alfred_thread_does_not_carry() {
    let _one = ONE.lock().await;
    pretend(false, false);
    let (state, _dir) = crate::clients::testing::test_state();
    assert!(traces(&state).is_empty());
    let heard = crate::voice::use_mute_voice().await;

    end_of_turn(&state, "fil", "Voilà. <say>Le [chargeur](alfred://page/x) est **prêt**.</say>", None).await;
    assert_eq!(journal(&state, "fil", 1).await.len(), 1);
    assert!(traces(&state).is_empty(), "{:?}", traces(&state));

    end_of_turn(&state, "fil", "<say>Le panier est prêt.</say>", Some("Je commande ?")).await;
    assert_eq!(journal(&state, "fil", 2).await.len(), 2);
    let written = traces(&state);
    assert_eq!(written.len(), 1, "{written:?}");
    assert_eq!(written[0]["text"], "Le panier est prêt. Je commande ?");

    let answer = replay(&state, &json!({ "conversation": "fil", "phrase": "T3 Code : J’ai fini." })).await.unwrap();
    tokio::time::sleep(Duration::from_millis(150)).await;
    crate::voice::drop_voice().await;
    assert_eq!(answer["spoken"], true);
    assert_eq!(heard().last().unwrap(), "T3 Code : J’ai fini.", "redite telle quelle");
    assert_eq!((said::list(&state, "fil").unwrap().len(), traces(&state).len()), (2, 1));
}

/// Journal illisible : la voix parle quand même, et la trace s’écrit.
#[tokio::test(flavor = "multi_thread")]
async fn a_broken_journal_never_mutes_the_voice() {
    let _one = ONE.lock().await;
    pretend(false, false);
    let (state, _dir) = crate::clients::testing::test_state();
    assert!(traces(&state).is_empty());
    state.app_db.lock().unwrap().execute_batch("DROP TABLE voice_said;").unwrap();
    let heard = crate::voice::use_mute_voice().await;
    speak_reply(&state, 0, "agent:t3", "<say>C’est fait.</say>", now(), false, false, None, None).await;
    for _ in 0..200 {
        if !traces(&state).is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    crate::voice::drop_voice().await;
    assert_eq!(heard(), ["C’est fait."]);
    assert_eq!(traces(&state).len(), 1);
}
