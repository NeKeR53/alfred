//! Ce qui se dit s’écrit (AP-153, AP-159) : le journal des phrases dites et le fil, avec un faux moteur de voix. Rien
//! n’est joué.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::speak_reply;
use crate::kernel::state::AppState;
use crate::voice::elsewhere::tests::{pretend, pretend_call, ONE};
use crate::voice::reply::{replay, speak_turn};
use crate::voice::said;

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn traces(state: &AppState) -> Vec<Value> {
    crate::agents::agent_traces::list(state, 10).unwrap().into_iter().filter(|trace| trace["kind"] == "spoken").collect()
}

fn asked(state: &AppState) -> Vec<Value> {
    crate::agents::agent_traces::list(state, 10).unwrap().into_iter().filter(|trace| trace["kind"] == "asked").collect()
}

/// Pose une question par l’outil des agents ; rend son identifiant et l’heure d’avant.
async fn ask(state: &Arc<AppState>, conversation: &str, args: Value) -> (String, i64) {
    let since = now();
    let answer = crate::entry::agent_tools::run_tool(state, conversation, "ask_user", &args).await.unwrap();
    (answer["asked"].as_str().unwrap().to_string(), since)
}

async fn turn(state: &Arc<AppState>, conversation: &str, text: &str, since: i64, origin: &str) -> Value {
    let args = json!({ "conversation": conversation, "text": text, "since": since, "origin": origin });
    speak_turn(state, &args).await.unwrap()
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
    let (state, _dir) = crate::accounts::clients::testing::test_state();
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

/// Dans le fil d’Alfred, la phrase marquée est déjà écrite ; une phrase ajoutée ne l’est pas, et elle seule laisse une
/// trace. Une réécoute n’écrit rien.
#[tokio::test(flavor = "multi_thread")]
async fn a_trace_is_left_only_for_what_alfred_thread_does_not_carry() {
    let _one = ONE.lock().await;
    pretend(false, false);
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    assert!(traces(&state).is_empty());
    let heard = crate::voice::use_mute_voice().await;

    end_of_turn(&state, "fil", "Voilà. <say>Le [chargeur](alfred://page/x) est **prêt**.</say>", None).await;
    assert_eq!(journal(&state, "fil", 1).await.len(), 1);
    assert!(traces(&state).is_empty(), "{:?}", traces(&state));

    end_of_turn(&state, "fil", "<say>Le panier est prêt.</say>", Some("Je commande ?")).await;
    assert_eq!(journal(&state, "fil", 2).await.len(), 2);
    let written = traces(&state);
    assert_eq!(written.len(), 1, "{written:?}");
    assert_eq!(written[0]["text"], "Je commande ?", "la phrase marquée est dans la réponse");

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
    let (state, _dir) = crate::accounts::clients::testing::test_state();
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

/// AP-159 : la question posée par `ask_user` s’écrit dans le fil ; la voix la dit, elle y est notée dite, et aucune
/// autre ligne ne s’écrit.
#[tokio::test(flavor = "multi_thread")]
async fn a_spoken_question_is_written_once_and_noted_as_said() {
    let _one = ONE.lock().await;
    pretend(false, false);
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    assert!(traces(&state).is_empty());
    let heard = crate::voice::use_mute_voice().await;
    let (id, since) = ask(&state, "fil-dit", json!({ "question": "Je commande ?", "choices": ["Oui", "Non"] })).await;
    assert_eq!(asked(&state)[0]["say"], Value::Null, "pas encore dite");
    let answer = turn(&state, "fil-dit", "<say>Le panier est prêt.</say> Il coûte 45 €.", since, "voice").await;
    journal(&state, "fil-dit", 1).await;
    crate::voice::drop_voice().await;
    super::pill().forget(&id);

    assert_eq!(answer["phrase"], "Le panier est prêt. Je commande ?");
    assert_eq!(heard(), ["Le panier est prêt.", "Je commande ?"]);
    assert!(traces(&state).is_empty(), "{:?}", traces(&state));
    let asked = asked(&state);
    assert_eq!(asked.len(), 1);
    assert_eq!((&asked[0]["text"], &asked[0]["say"]), (&json!("Je commande ?\n\n- Oui\n- Non"), &json!("Je commande ?")));
    assert_eq!((&asked[0]["from"], &asked[0]["conversation"]), (&json!("alfred"), &json!("fil-dit")));
}

/// La phrase marquée et la question sont toutes deux dans la réponse, loin l’une de l’autre : rien de plus ne s’écrit.
#[tokio::test(flavor = "multi_thread")]
async fn sentences_written_apart_leave_no_trace() {
    let _one = ONE.lock().await;
    pretend(false, false);
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    assert!(traces(&state).is_empty());
    let heard = crate::voice::use_mute_voice().await;
    let reply = "<say>Le panier est prêt.</say>\n\nIl coûte 45 €.\n\nJe commande ?";
    end_of_turn(&state, "fil", reply, Some("Je commande ?")).await;
    journal(&state, "fil", 1).await;
    crate::voice::drop_voice().await;
    assert_eq!(heard(), ["Le panier est prêt.", "Je commande ?"]);
    assert!(traces(&state).is_empty(), "{:?}", traces(&state));
}

/// Voix tue (un appel en cours) : la question tapée est écrite, sans être notée dite.
#[tokio::test(flavor = "multi_thread")]
async fn a_silent_question_is_written_and_not_marked() {
    let _one = ONE.lock().await;
    pretend_call();
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let heard = crate::voice::use_mute_voice().await;
    let (id, since) = ask(&state, "fil-muet", json!({ "question": "Quel titre ?", "choices": ["Oui", "Non"] })).await;
    let answer = turn(&state, "fil-muet", "", since, "typed").await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    crate::voice::drop_voice().await;
    super::pill().forget(&id);
    pretend(false, false);
    assert_eq!(answer["spoken"], false);
    assert!(heard().is_empty(), "{:?}", heard());
    assert_eq!((&asked(&state)[0]["text"], &asked(&state)[0]["say"]), (&json!("Quel titre ?\n\n- Oui\n- Non"), &Value::Null));
}

/// `<say aloud>` se dit pour une demande tapée ; `<say>` seul ne se dit pas.
#[tokio::test(flavor = "multi_thread")]
async fn a_typed_request_is_read_aloud_only_on_demand() {
    let _one = ONE.lock().await;
    pretend(false, false);
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    assert!(traces(&state).is_empty());
    let heard = crate::voice::use_mute_voice().await;
    let quiet = turn(&state, "tape", "<say>Paul arrive jeudi.</say>", now(), "typed").await;
    let aloud = turn(&state, "tape", "<say aloud>Paul arrive jeudi.</say> Détail.", now(), "typed").await;
    journal(&state, "tape", 1).await;
    crate::voice::drop_voice().await;
    assert_eq!((&quiet["phrase"], &aloud["phrase"]), (&Value::Null, &json!("Paul arrive jeudi.")));
    assert_eq!(heard(), ["Paul arrive jeudi."]);
    assert!(traces(&state).is_empty(), "écrite dans la réponse : {:?}", traces(&state));
}

/// Un autre agent, son passage et un délégué : une seule ligne par question, à son nom pour l’autre agent, sans trace
/// « Information » en double. Les autres fils montrent les leurs.
#[tokio::test(flavor = "multi_thread")]
async fn each_thread_reads_its_own_questions() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let saved = crate::agents::agent_roster::save_by_user(&state, &json!({ "name": "T3 Code", "mission": "Code." })).unwrap();
    let agent = saved["id"].as_str().unwrap().to_string();
    crate::agents::agent_roster::bind(&state, "c-code", &agent).unwrap();
    {
        let db = state.app_db.lock().unwrap();
        let passage = crate::kernel::app_db::AgentScope { module: "automatisation:relances".into(), ..Default::default() };
        crate::kernel::app_db::set_agent_scope(&db, "auto-code", &passage).unwrap();
        db.execute("INSERT INTO agent_bindings (conversation, agent) VALUES ('auto-code', ?1)", [&agent]).unwrap();
    }
    let (first, _) = ask(&state, "c-code", json!({ "question": "Je pousse ?", "choices": ["Oui", "Non"] })).await;
    let (second, _) = ask(&state, "auto-code", json!({ "question": "Je relance ?", "choices": ["Oui", "Non"] })).await;
    let (third, _) = ask(&state, "fil", json!({ "question": "Je note ?", "choices": ["Oui", "Non"] })).await;
    for id in [first, second, third] {
        super::pill().forget(&id);
    }
    let read = |conversation: Option<&str>| -> Vec<String> {
        let traces = crate::agents::agent_traces::list_for(&state, 10, conversation).unwrap();
        assert!(traces.iter().all(|trace| trace["kind"] == "asked"), "{traces:?}");
        traces.iter().map(|trace| trace["text"].as_str().unwrap().to_string()).collect()
    };
    // Le fil d’Alfred les montre toutes.
    assert_eq!(read(None), ["T3 Code : Je pousse ?\n\n- Oui\n- Non", "T3 Code : Je relance ?\n\n- Oui\n- Non", "Je note ?\n\n- Oui\n- Non"]);
    assert_eq!(read(Some("c-code")), ["T3 Code : Je pousse ?\n\n- Oui\n- Non", "T3 Code : Je relance ?\n\n- Oui\n- Non"]);
    assert_eq!(read(Some("fil")), ["Je note ?\n\n- Oui\n- Non"]);
    assert_eq!(read(Some("ailleurs")), Vec::<String>::new());
    let command = crate::accounts::clients::testing::invoke(&state, "roster.traces", json!({ "conversation": "fil" })).await.unwrap();
    assert_eq!(command.as_array().unwrap().len(), 1);
}

/// La question d’un délégué s’écrit chez celle qui lui a confié la tâche, où sa réponse arrivera.
#[tokio::test(flavor = "multi_thread")]
async fn a_delegate_question_is_written_where_its_answer_goes() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let tasks = json!({ "tasks": [{ "key": "notes", "goal": "Module notes" }] });
    crate::entry::agent_tools::run_tool(&state, "donneur", "delegate", &tasks).await.unwrap();
    let ready = crate::agents::delegation::claim(&state, None, &[], &[]).unwrap();
    crate::agents::delegation::attach(&state, ready[0]["id"].as_str().unwrap(), "delegue-dit").unwrap();
    let (id, _) = ask(&state, "delegue-dit", json!({ "question": "Je continue ?", "choices": ["Oui", "Non"] })).await;
    super::pill().forget(&id);
    let asked = asked(&state);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!((&asked[0]["conversation"], &asked[0]["text"]), (&json!("donneur"), &json!("Je continue ?\n\n- Oui\n- Non")));
}
