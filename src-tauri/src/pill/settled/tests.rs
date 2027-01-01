//! AP-182 : la suite d’une question répondue s’annonce et ne se garde pas ; tout le reste reste.



use std::sync::Arc;
use serde_json::json;
use crate::pill::answered_turns::KEPT;
use super::super::questions::{self, Answer};
use super::super::stack::Card;
use super::super::tell::{self, Told};
use super::super::{contents, kept, now_ms, pill, typed, Report};
use super::*;
use crate::accounts::clients::testing::test_state;

const LONG: &str = "Le mail est parti.\n\nBonjour Madame Martin,\n\nVoici le devis du portail : 12 400 €. Il reste valable un mois. La pose prend deux jours, à partir du 12 janvier. Un acompte de 30 % réserve la date.\n\nBien cordialement,\nAlex";

fn asked(pill: &mut Pill, question: &str, conversation: &str, turn: &str) -> String {
    let args = json!({ "question": question, "choices": ["Envoyer", "Attendre"] });
    let mut question = questions::parse(&args, conversation, "Alfred", now_ms()).unwrap();
    question.turn = Some(turn.into());
    let id = question.id.clone();
    pill.enqueue(question).unwrap();
    id
}

/// Sa réponse part, et le tour `reply` la reçoit : ce que font `answer` et `send_to_alfred`.
fn answer(pill: &mut Pill, id: &str, reply: &str) {
    assert!(matches!(pill.answer(id, Answer::Choice("1".into())), super::super::Effect::Send { .. }));
    pill.settle_turn(reply);
    pill.delivered(id, true);
}

/// Le tour finit, sa nouvelle passe dans la barre, puis s’en va.
fn finishes(pill: &mut Pill, turn: &str, text: &str, asks: bool, failed: bool) {
    // Le geste du « oui » est joué.
    (pill.phase, pill.done) = (Phase::Closed, None);
    pill.fold_stack();
    assert!(pill.worked(Some(turn), "fil", text, i64::MAX, asks, failed, None, None));
    pill.next_report();
    pill.set_news_aside();
    pill.shelve();
}

/// Ce qui se retrouve près de l’icône.
fn listed(pill: &Pill) -> Vec<String> {
    pill.cards()
        .into_iter()
        .map(|card| match card {
            Card::Question { question } => question.question,
            Card::News { report, .. } => report.text,
        })
        .collect()
}

fn follows(state: &Arc<AppState>, pill: &mut Pill, turn: &str) -> bool {
    let found = descends(turn, |mark| pill.is_settled(mark), |mission| crate::agents::delegation::asked_in(state, mission));
    if found {
        pill.settle_turn(turn);
    }
    found
}

fn mission(state: &Arc<AppState>, id: &str, asked_in: &str) {
    crate::agents::delegation::test_entrust(state, "fil", id);
    crate::agents::delegation::test_asked_in(state, id, asked_in);
}

/// Le cas relevé : la question posée au retour de la mission A, la réponse, la mission B confiée dans ce tour, puis son
/// retour. Le résultat arrive deux tours après la réponse, et une troisième génération le suit aussi.
#[test]
fn the_result_two_turns_after_the_answer_is_not_kept() {
    let (state, _dir) = test_state();
    mission(&state, "a182-a", "pill-demande");
    mission(&state, "a182-b", "pill-reponse");
    mission(&state, "a182-c", "task:a182-b:2");
    mission(&state, "a182-autre", "pill-demande");
    let mut pill = Pill::default();
    let id = asked(&mut pill, "Envoyer le devis à Mme Martin ?", "fil", "task:a182-a:1");
    answer(&mut pill, &id, "pill-reponse");
    for turn in ["task:a182-b:2", "task:a182-c:3"] {
        assert!(follows(&state, &mut pill, turn), "{turn}");
        finishes(&mut pill, turn, LONG, false, false);
        assert_eq!((listed(&pill), pill.count()), (Vec::new(), 0), "{turn}");
    }
    assert!(!pill.contents.is_empty(), "le texte long reste lisible depuis sa conversation");
    assert!(!follows(&state, &mut pill, "task:a182-autre:4"), "confiée avant la réponse : elle reste");
    finishes(&mut pill, "task:a182-autre:4", "Le relevé est fait.", false, false);
    assert_eq!(listed(&pill), ["Le relevé est fait."]);
}

#[test]
fn a_relaunched_mission_follows_the_turn_that_relaunches_it() {
    let (state, _dir) = test_state();
    mission(&state, "a182-r", "pill-avant");
    let mut pill = Pill::default();
    pill.settle_turn("pill-reponse");
    assert!(!follows(&state, &mut pill, "task:a182-r:1"));
    pill.asked_again("a182-r", true);
    assert!(follows(&state, &mut pill, "task:a182-r:2"));
    pill.asked_again("a182-r", false);
    assert!(!follows(&state, &mut pill, "task:a182-r:3"), "relancée pour autre chose : sa carte reste");
}

/// Échec, nouvelle question, contenu demandé et information sans lien restent.
#[test]
fn what_still_concerns_him_stays() {
    let mut pill = Pill::default();
    let id = asked(&mut pill, "Envoyer le devis ?", "fil", "t-pose");
    answer(&mut pill, &id, "t-reponse");
    finishes(&mut pill, "t-reponse", "L’envoi a échoué.", false, true);
    assert_eq!((listed(&pill), pill.count()), (vec!["L’envoi a échoué.".into()], 1));
    pill.settle_turn("t-suite");
    finishes(&mut pill, "t-suite", "Je relance Paul aussi ?", true, false);
    assert_eq!(pill.count(), 2);
    finishes(&mut pill, "t-libre", "Trois images sont prêtes.", false, false);
    assert!(listed(&pill).iter().any(|text| text == "Trois images sont prêtes."));
    // Un contenu qu’il a demandé à voir, même pendant le tour de sa réponse.
    let content = pill.announce_text("fil", None, "Devis", LONG).unwrap();
    pill.told(Report { content: Some(content), asked_to_see: true, turn: Some("t-reponse".into()), settled: true, ..Report::of("fil", "Devis") });
    pill.shelve();
    assert!(listed(&pill).iter().any(|text| text == "Devis"));
    // Elle part après une heure, comme avant (AP-176).
    for seen in &mut pill.later {
        seen.report.stamp.at -= 61 * 60_000;
    }
    pill.prune_later();
    assert!(!listed(&pill).iter().any(|text| text == "Trois images sont prêtes."));
}

#[test]
fn only_the_answered_question_takes_its_result_away() {
    let mut pill = Pill::default();
    let first = asked(&mut pill, "Envoyer le devis ?", "fil", "t1");
    asked(&mut pill, "Réserver la date ?", "autre", "t2");
    answer(&mut pill, &first, "t3");
    finishes(&mut pill, "t3", "C’est envoyé.", false, false);
    finishes(&mut pill, "t4", "La date est libre.", false, false);
    assert_eq!(listed(&pill), ["Réserver la date ?", "La date est libre."]);
}

/// « 2 nouvelles » : seule celle qui est réglée part ; réglées toutes les deux, la carte part.
#[test]
fn a_group_loses_only_what_is_settled() {
    for all in [false, true] {
        let mut pill = Pill::default();
        pill.settle_turn("t1");
        if all {
            pill.settle_turn("t2");
        }
        for (turn, text) in [("t1", "C’est envoyé."), ("t2", "La date est libre.")] {
            assert!(pill.worked(Some(turn), turn, text, i64::MAX, false, false, None, None));
        }
        pill.next_report();
        assert!(matches!(&pill.phase, Phase::Report { report } if report.members.len() == 2));
        pill.set_news_aside();
        pill.shelve();
        assert_eq!(listed(&pill), if all { Vec::new() } else { vec!["La date est libre.".to_string()] });
    }
}

/// Le tour a pu s’annoncer avant que sa marque n’arrive (réponse écrite dans le fil).
#[test]
fn what_the_turn_already_said_leaves_with_its_mark() {
    let mut pill = Pill::default();
    finishes(&mut pill, "t1", "C’est envoyé.", false, false);
    assert_eq!(listed(&pill).len(), 1);
    pill.settle_turn("t1");
    assert!(listed(&pill).is_empty());
}

#[test]
fn a_restart_between_the_answer_and_the_result_keeps_the_link() {
    let (state, _dir) = test_state();
    mission(&state, "a182-d", "pill-reponse");
    let mut before = Pill::default();
    before.settle_turn("pill-reponse");
    let db = state.app_db.lock().unwrap();
    crate::kernel::app_db::set_setting(&db, SETTING, &json!(before.saved_settled())).unwrap();
    crate::kernel::app_db::set_setting(&db, kept::CARDS_SETTING, &before.saved_cards()).unwrap();
    let mut pill = Pill::default();
    kept::restore(&db, &mut pill).unwrap();
    drop(db);
    assert!(follows(&state, &mut pill, "task:a182-d:1"));
    finishes(&mut pill, "task:a182-d:1", "C’est envoyé.", false, false);
    assert!(listed(&pill).is_empty());
}

#[test]
fn the_marks_stay_bounded() {
    let mut pill = Pill::default();
    for rank in 0..KEPT + 20 {
        pill.settle_turn(&format!("t{rank}"));
    }
    assert_eq!(pill.saved_settled().len(), KEPT);
    assert!(pill.is_settled(&format!("t{}", KEPT + 19)) && !pill.is_settled("t0"));
}

/// Écrite dans le fil, ou sur la carte d’accord de la conversation : la suite du tour qui l’a posée est réglée.
#[test]
fn an_answer_given_in_the_conversation_settles_the_turn_that_asked() {
    let mut pill = Pill::default();
    asked(&mut pill, "Envoyer le devis ?", "fil", "t1");
    let written = typed::Typed { conversation: "fil".into(), agent: "alfred".into(), thread: true, since: 0, text: "Envoyer".into() };
    assert!(pill.typed(&written).is_some());
    assert!(pill.is_settled("t1"));

    let accord = asked(&mut pill, "Écrire à Paul ?", "c9", "t2");
    pill.queue.iter_mut().find(|question| question.id == accord).unwrap().approval = Some(crate::pill::question::Approval { id: "accord-1".into(), detail: String::new(), options: Vec::new() });
    pill.approval_answered("accord-1");
    assert!(pill.is_settled("t2"));
}

/// Fermée par un agent : répondue, la suite est réglée ; remplacée ou dépassée, rien ne change.
#[tokio::test(flavor = "multi_thread")]
async fn a_question_closed_elsewhere_settles_only_when_it_was_answered() {
    let (state, _dir) = test_state();
    for (conversation, reason, settled) in [("a182-repondue", "answered", true), ("a182-depassee", "expired", false)] {
        let id = asked(&mut pill(), "Envoyer le devis ?", conversation, &format!("{conversation}-tour"));
        let told = crate::entry::agent_tools::run_tool(&state, conversation, "close_question", &json!({ "id": id, "reason": reason })).await.unwrap();
        assert_eq!(told["closed"], json!(true), "{told}");
        assert_eq!(pill().is_settled(&format!("{conversation}-tour")), settled, "{reason}");
    }
}

/// Question d’une automatisation : le résultat du passage n’a pas de ligne dans la cloche ; une panne et un contenu montré
/// exprès en ont une. Le passage fini, le suivant redevient ordinaire.
#[tokio::test(flavor = "multi_thread")]
async fn the_result_of_an_answered_run_keeps_no_line() {
    let (state, _dir) = test_state();
    let mut events = state.events.subscribe();
    let mut lines = move || {
        let mut titles = Vec::new();
        while let Ok(event) = events.try_recv() {
            if event.name == tell::TOLD_EVENT {
                titles.push(event.payload["title"].as_str().unwrap_or_default().to_string());
            }
        }
        titles
    };
    let mut card = questions::parse(&json!({ "question": "Je relance ?", "choices": ["Oui", "Non"] }), "automation:a182-veille", "Alfred", now_ms()).unwrap();
    card.automation = Some("a182-veille".into());
    let id = card.id.clone();
    pill().enqueue(card).unwrap();
    let _ = pill().answer(&id, Answer::Choice("1".into()));
    let said = |title, failed, show: Option<&str>| {
        let show = show.map(|text| contents::of_text("agent:alfred", "Alfred", title, text));
        tell::tell(&state, Told { agent: "alfred", title, run: Some("a182-veille"), bell: true, failed, show, ..Told::default() });
    };
    said("Relance faite", false, None);
    said("Relance impossible", true, None);
    said("Le devis", false, Some(LONG));
    assert_eq!(lines(), ["Relance impossible", "Le devis"]);
    crate::pill::ended_runs::passage_ended("a182-veille");
    said("Relevé du soir", false, None);
    assert_eq!(lines(), ["Relevé du soir"]);
}

#[test]
fn the_mission_is_read_from_its_turn() {
    let ids: Vec<Option<&str>> = ["task:m1:12", "mission-m2:12", "pill-r", "task:", "worker-w:1"].into_iter().map(mission_of).collect();
    assert_eq!(ids, [Some("m1"), Some("m2"), None, None, None]);
}

/// Règle 4 : la réponse partie, le travail en cours n’ouvre aucune carte ; l’agent se voit près de l’icône.
#[test]
fn nothing_new_to_find_while_the_work_goes_on() {
    let mut pill = Pill::default();
    let id = asked(&mut pill, "Envoyer le devis à Mme Martin ?", "fil", "t-pose");
    assert_eq!(pill.count(), 1);
    answer(&mut pill, &id, "t-reponse");
    assert_eq!((listed(&pill), pill.count()), (Vec::new(), 0));
    finishes(&mut pill, "t-reponse", "Builder s’en occupe.", false, false);
    assert_eq!((listed(&pill), pill.count()), (Vec::new(), 0));
}

/// La réponse dite à la pastille, trop longue pour la barre : elle s’annonce, puis ne se garde pas.
#[test]
fn a_long_reply_to_the_answer_is_said_and_not_kept() {
    let mut pill = Pill::default();
    let id = asked(&mut pill, "Envoyer le devis ?", "fil", "t-pose");
    answer(&mut pill, &id, "t-reponse");
    pill.closing_loop = true;
    (pill.phase, pill.done) = (Phase::Closed, None);
    pill.fold_stack();
    assert!(pill.replied(u64::MAX, "fil", LONG, i64::MAX, None));
    pill.next_report();
    pill.set_news_aside();
    pill.shelve();
    assert_eq!((listed(&pill), pill.count()), (Vec::new(), 0));
}
