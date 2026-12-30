//! AP-167 : chaque type de carte, par chaque sortie, et un redémarrage.

use rusqlite::params;
use serde_json::{json, Value};

use super::super::questions::Question;
use super::super::stack::Card;
use super::super::{icon, Phase, Pill, Report, Showing, Surface};
use super::*;
use crate::accounts::clients::testing::test_state;

const MAIL: &str = "Bonjour,\n\nLe devis du portail est prêt : 12 400 €.\n\nPaul";

/// Un contenu qu’il a demandé à voir : sa carte attend.
fn asked_content(pill: &mut Pill, title: &str) -> Question {
    let id = pill.announce_text("agent:mails", Some("Mails"), title, MAIL).unwrap();
    pill.told(Report { title: Some(title.into()), content: Some(id.clone()), asked_to_see: true, ..Report::of("agent:mails", MAIL) });
    pill.shelve();
    stored(pill, &id)
}

fn stored(pill: &Pill, id: &str) -> Question {
    pill.contents.iter().find(|known| known.question.id == id).unwrap().question.clone()
}

fn broken(pill: &mut Pill, title: &str) -> Question {
    let id = pill.announce_text("agent:mails", Some("Mails"), title, MAIL).unwrap();
    pill.told(Report { title: Some(title.into()), content: Some(id.clone()), failed: true, ..Report::of("agent:mails", MAIL) });
    pill.shelve();
    // Une panne pas encore dite attend dans `reports` ; elle se dit puis attend.
    pill.next_report();
    pill.set_news_aside();
    stored(pill, &id)
}

fn information(pill: &mut Pill, text: &str) -> String {
    let report = Report::of("c1", text);
    let id = report.stamp.id.clone();
    pill.keep(Phase::Report { report });
    id
}

/// (titre ou texte, « à retrouver », montré)
fn cards(pill: &Pill) -> Vec<(String, bool, bool)> {
    pill.cards()
        .into_iter()
        .filter_map(|card| match card {
            Card::News { report, seen, opened, .. } => Some((report.title.clone().unwrap_or_else(|| report.text.clone()), seen, opened)),
            Card::Question { .. } => None,
        })
        .collect()
}

fn one(title: &str, seen: bool, opened: bool) -> Vec<(String, bool, bool)> {
    vec![(title.into(), seen, opened)]
}

fn open_and_draw(pill: &mut Pill, question: Question) {
    let id = question.id.clone();
    pill.open_content(question);
    pill.follow_opening();
    assert!(pill.drawn(&id));
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Way {
    Cross,
    Escape,
    Icon,
    Link,
}

fn leave(pill: &mut Pill, way: Way) {
    match way {
        Way::Cross => pill.close_preview(),
        Way::Escape => pill.step_back(),
        Way::Icon => pill.press(),
        Way::Link => {
            let from = pill.showing().unwrap();
            assert!(matches!(from, Showing::Content(_)));
            pill.leave_for_link(&from);
        }
    }
    pill.follow_opening();
}

/// Éteint puis rallumé : ce que la base garde, relu dans une pastille neuve.
fn restarted(pill: &mut Pill) -> Pill {
    let (state, _dir) = test_state();
    let db = state.app_db.lock().unwrap();
    pill.mark_carded();
    for known in &pill.contents {
        contents::write(&db, known).unwrap();
    }
    crate::kernel::app_db::set_setting(&db, CARDS_SETTING, &pill.saved_cards()).unwrap();
    let mut again = Pill::default();
    restore(&db, &mut again).unwrap();
    again
}

#[test]
fn a_content_leaves_the_screen_and_is_found_again_by_every_way_out() {
    for way in [Way::Cross, Way::Escape, Way::Icon, Way::Link] {
        let mut pill = Pill::default();
        let question = asked_content(&mut pill, "Mail de Paul");
        let id = question.id.clone();
        open_and_draw(&mut pill, question);
        assert_eq!(pill.count(), 0, "{way:?} : montré, il n’attend pas");
        leave(&mut pill, way);
        assert!(pill.preview.is_none() && pill.phase == Phase::Closed, "{way:?}");
        if way == Way::Link {
            // Un lien suivi : « 1 » sur l’icône, le contenu de nouveau à lire.
            assert_eq!((pill.count(), cards(&pill)), (1, one("Mail de Paul", false, false)), "{way:?}");
            assert!(!pill.contents[0].is_read());
        } else {
            assert_eq!((pill.count(), cards(&pill)), (0, one("Mail de Paul", true, true)), "{way:?}");
        }
        let again = restarted(&mut pill);
        assert_eq!((again.count(), cards(&again)), (usize::from(way == Way::Link), cards(&pill)), "{way:?}");
        assert!(again.phase == Phase::Closed && again.shown().is_none() && again.reports.is_empty(), "rien ne surgit");
        assert!(again.holds_content(&id), "{way:?} : le contenu revient avec sa carte");
    }
}

#[test]
fn a_view_still_open_at_shutdown_comes_back() {
    for drawn in [false, true] {
        let mut pill = Pill::default();
        let question = asked_content(&mut pill, "Mail de Paul");
        pill.open_content(question.clone());
        if drawn {
            pill.drawn(&question.id);
        }
        let again = restarted(&mut pill);
        assert_eq!((again.count(), cards(&again)), (usize::from(!drawn), one("Mail de Paul", drawn, drawn)));
    }
}

#[test]
fn a_breakdown_enlarged_then_closed_still_counts() {
    for way in [Way::Cross, Way::Escape, Way::Link] {
        let mut pill = Pill::default();
        let question = broken(&mut pill, "Relève en panne");
        assert_eq!(pill.count(), 1);
        open_and_draw(&mut pill, question);
        leave(&mut pill, way);
        assert_eq!((pill.count(), cards(&pill)), (1, one("Relève en panne", false, false)), "{way:?}");
        let again = restarted(&mut pill);
        assert_eq!((again.count(), cards(&again)), (1, one("Relève en panne", false, false)), "{way:?}");
    }
    // Sans contenu, une panne survit aussi à un redémarrage.
    let mut pill = Pill::default();
    pill.keep(Phase::Failed { message: "Service injoignable".into(), conversation: Some("c1".into()) });
    let again = restarted(&mut pill);
    assert_eq!((again.count(), again.news()[0].failed, again.news()[0].text.as_str()), (1, true, "Service injoignable"));
}

#[test]
fn an_information_leaves_the_screen_without_being_lost() {
    for way in [Way::Cross, Way::Escape] {
        let mut pill = Pill::default();
        information(&mut pill, "C’est dans le panier.");
        assert_eq!((pill.count(), cards(&pill)), (0, one("C’est dans le panier.", true, false)), "{way:?}");
        let again = restarted(&mut pill);
        assert_eq!((again.count(), cards(&again)), (0, one("C’est dans le panier.", true, false)));
    }
    // Pas encore dite à l’arrêt : elle revient « à retrouver ».
    let mut pill = Pill::default();
    pill.told(Report::of("c1", "Relevé fait."));
    let again = restarted(&mut pill);
    assert_eq!((again.count(), cards(&again), again.reports.len()), (0, one("Relevé fait.", true, false), 0));
    // Lue en grand (« voir »), elle reste, « déjà ouverte ».
    let mut pill = Pill::default();
    let id = information(&mut pill, "Un compte rendu court.");
    pill.open_news(&id);
    pill.follow_opening();
    let content = pill.preview.as_ref().unwrap().0.clone();
    pill.drawn(&content);
    leave(&mut pill, Way::Cross);
    assert_eq!(cards(&pill), one("Un compte rendu court.", true, true));
}

#[test]
fn a_long_answer_opened_from_nowhere_gets_one_card() {
    let mut pill = Pill::default();
    let id = pill.announce_text("pastille", None, "Réponse", MAIL).unwrap();
    let question = stored(&pill, &id);
    open_and_draw(&mut pill, question.clone());
    leave(&mut pill, Way::Cross);
    assert_eq!(cards(&pill), one("Réponse", true, true));
    // Rouvert puis refermé : jamais deux cartes.
    open_and_draw(&mut pill, question.clone());
    assert!(cards(&pill).is_empty(), "il est devant lui");
    leave(&mut pill, Way::Escape);
    assert_eq!(cards(&pill), one("Réponse", true, true));
    // Par un lien, sa carte attend, une seule.
    open_and_draw(&mut pill, question);
    leave(&mut pill, Way::Link);
    assert_eq!((pill.count(), cards(&pill)), (1, one("Réponse", false, false)));
}

#[test]
fn three_news_opened_together_give_their_three_cards_back() {
    for way in [Way::Cross, Way::Link] {
        let mut pill = Pill::default();
        for title in ["Un", "Deux", "Trois"] {
            let id = pill.announce_text("agent:mails", Some("Mails"), title, MAIL).unwrap();
            pill.told(Report { title: Some(title.into()), content: Some(id), asked_to_see: true, ..Report::of("agent:mails", MAIL) });
        }
        assert!(pill.next_report());
        let Phase::Report { report } = &pill.phase else { panic!("{:?}", pill.phase) };
        let group = report.content.clone().unwrap();
        let question = stored(&pill, &group);
        open_and_draw(&mut pill, question);
        leave(&mut pill, way);
        let mut titles: Vec<String> = cards(&pill).into_iter().map(|card| card.0).collect();
        titles.sort();
        assert_eq!(titles, ["Deux", "Trois", "Un"], "{way:?}");
        assert_eq!(pill.count(), if way == Way::Link { 3 } else { 0 });
        assert_eq!(restarted(&mut pill).cards().len(), 3, "{way:?}");
    }
}

#[test]
fn what_is_found_again_is_never_counted_nor_popped() {
    let mut pill = Pill::default();
    information(&mut pill, "Relevé fait.");
    assert_eq!((pill.count(), pill.view("").awaiting, pill.view("").cards.len()), (0, 0, 1));
    assert_eq!(pill.look(false, false, false), icon::Look::Rest);
    let view = serde_json::to_value(pill.view("")).unwrap();
    assert_eq!((view["cards"][0]["seen"].as_bool(), view["cards"][0]["opened"].as_bool()), (Some(true), None));
    // La pop-up d’une question ne montre que ce qui attend ; répondre à la dernière la replie.
    let question = super::super::questions::parse(&json!({ "question": "Je publie ?", "choices": ["Oui", "Non"] }), "c2", "Alfred", now_ms()).unwrap();
    pill.enqueue(question.clone()).unwrap();
    assert!(pill.stack.open && pill.stack_popped());
    assert_eq!(pill.cards().len(), 1);
    pill.forget(&question.id);
    pill.settle_stack();
    assert!(!pill.stack.open, "aucune vieille carte ne surgit");
    // Ouverte d’un geste, répondre à la dernière replie aussi.
    pill.enqueue(question.clone()).unwrap();
    pill.fold_stack();
    pill.press();
    assert!(pill.stack.open && !pill.stack_popped() && pill.cards().len() == 2);
    pill.forget(&question.id);
    pill.settle_stack();
    assert!(!pill.stack.open);
    // Mais la carte partie était à retrouver : la pile reste sur les autres.
    information(&mut pill, "Autre fait.");
    pill.press();
    assert!(pill.stack.open);
    pill.list_stack(false);
    let front = pill.front().unwrap();
    pill.close_card(&front);
    assert!(pill.stack.open && pill.cards().len() == 1);
}

#[test]
fn the_icon_opens_what_is_found_again() {
    let mut pill = Pill::default();
    pill.press();
    assert!(!pill.stack.open && pill.shows_agents(), "rien du tout : les agents");
    pill.press();
    information(&mut pill, "Un.");
    pill.press();
    assert!(pill.stack.open && !pill.view("").stack.unwrap().list, "une seule : sa carte");
    assert!(pill.view("").agents, "les agents au travail restent visibles avec la pile");
    pill.press();
    information(&mut pill, "Deux.");
    pill.press();
    assert!(pill.stack.open && pill.view("").stack.unwrap().list, "plusieurs : la liste");
    assert!(pill.view("").agents);
    pill.press();
    // La réponse récente passe devant, sauf si une carte vue est rentrée depuis.
    pill.recent = Some(("Fait.".into(), None, std::time::Instant::now()));
    pill.press();
    assert!(matches!(pill.phase, Phase::Reply { .. }));
    pill.press();
    pill.recent = Some(("Fait.".into(), None, std::time::Instant::now()));
    let question = asked_content(&mut pill, "Mail de Paul");
    open_and_draw(&mut pill, question);
    leave(&mut pill, Way::Cross);
    pill.press();
    assert!(pill.stack.open && pill.phase == Phase::Closed);
}

#[test]
fn only_his_own_gesture_takes_a_card_away() {
    let mut pill = Pill::default();
    let question = asked_content(&mut pill, "Mail de Paul");
    let content = question.id.clone();
    open_and_draw(&mut pill, question);
    leave(&mut pill, Way::Cross);
    information(&mut pill, "Relevé fait.");
    let plain = pill.later.back().unwrap().report.stamp.id.clone();
    // Ouvrir la cloche lit : rien ne part.
    pill.read_elsewhere(&plain);
    pill.read_elsewhere(&content);
    assert_eq!(pill.cards().len(), 2);
    // Lue dans son fil, une carte sans contenu part ; celle qui en a un reste.
    assert!(pill.seen("c1", None));
    assert!(!pill.seen("agent:mails", None));
    assert_eq!(cards(&pill), one("Mail de Paul", true, true));
    information(&mut pill, "Relevé fait.");
    let plain = pill.later.back().unwrap().report.stamp.id.clone();
    // × et le retrait dans la cloche.
    pill.close_card(&plain);
    pill.discard_card(&content);
    assert!(pill.cards().is_empty() && pill.holds_nothing());
    let again = restarted(&mut pill);
    assert!(again.cards().is_empty());
}

#[test]
fn close_all_and_undo_put_each_card_back_in_its_part() {
    let mut pill = Pill::default();
    broken(&mut pill, "Relève en panne");
    information(&mut pill, "Relevé fait.");
    let before = cards(&pill);
    pill.press();
    pill.close_all();
    assert!(pill.cards().is_empty());
    assert!(pill.undo_closing("stack:closing"));
    assert_eq!(cards(&pill), before);
    assert_eq!(pill.count(), 1);
    // Une pop-up ne montre que ce qui attend : « Tout fermer » ne touche pas ce qu’elle cache.
    pill.fold_stack();
    pill.open_popup(pill.unread[0].stamp.id.clone());
    pill.close_all();
    assert_eq!(cards(&pill), one("Relevé fait.", true, false));
}

/// Vieillit tout ce qu’il y a dans la liste.
fn older(pill: &mut Pill, minutes: i64) {
    for report in pill.unread.iter_mut().chain(pill.later.iter_mut().map(|seen| &mut seen.report)) {
        report.stamp.at -= minutes * MINUTE_MS;
    }
    for question in &mut pill.queue {
        question.asked_at -= minutes * MINUTE_MS;
    }
}

#[test]
fn only_five_informations_stay() {
    let mut pill = Pill::default();
    for rank in 0..8 {
        let report = Report::of("c1", &format!("Fait {rank}."));
        pill.put_later(Report { stamp: { let mut stamp = report.stamp.clone(); stamp.at += rank; stamp }, ..report }, false);
    }
    assert_eq!(pill.later.iter().filter(|seen| !seen.opened).count(), 5);
    assert_eq!(cards(&pill)[0].0, "Fait 7.", "la plus récente d’abord");
}

#[test]
fn after_an_hour_only_what_waits_for_him_stays() {
    let mut pill = Pill::default();
    let question = asked_content(&mut pill, "Mail de Paul");
    open_and_draw(&mut pill, question);
    leave(&mut pill, Way::Cross);
    information(&mut pill, "C’est fait.");
    asked_content(&mut pill, "Le compte rendu");
    broken(&mut pill, "Le tri des mails");
    older(&mut pill, 59);
    pill.prune_later();
    assert_eq!((pill.cards().len(), pill.count()), (4, 2), "moins d’une heure : tout est là");
    let leaves = pill.next_leaving().unwrap() - now_ms();
    assert!((0..=MINUTE_MS).contains(&leaves), "la prochaine part dans la minute : {leaves}");
    older(&mut pill, 2);
    pill.prune_later();
    // Ouverte ou non, une information ou un travail fini part. La panne attend sa décision.
    assert_eq!((cards(&pill), pill.count()), (one("Le tri des mails", false, false), 1));
    assert_eq!(pill.next_leaving(), None, "rien d’autre à retirer : aucun réveil");
    // Les anciennes, gardées d’avant l’arrêt, suivent la même règle.
    let mut before = Pill::default();
    information(&mut before, "Une vieille nouvelle.");
    older(&mut before, 90);
    let mut again = restarted(&mut before);
    again.prune_later();
    assert!(again.cards().is_empty());
}

#[test]
fn the_card_he_reads_waits_until_he_leaves_it() {
    let mut pill = Pill::default();
    information(&mut pill, "C’est fait.");
    pill.open_kept();
    pill.settle_stack();
    older(&mut pill, 61);
    pill.prune_later();
    assert_eq!(pill.cards().len(), 1, "sous ses yeux");
    pill.fold_stack();
    pill.prune_later();
    assert!(pill.cards().is_empty());
}

#[test]
fn the_list_goes_from_the_newest_to_the_oldest() {
    let mut pill = Pill::default();
    asked_content(&mut pill, "Le premier");
    older(&mut pill, 20);
    broken(&mut pill, "Le deuxième");
    older(&mut pill, 20);
    information(&mut pill, "Le troisième");
    pill.open_kept();
    assert_eq!(cards(&pill)[0].0, "Le deuxième", "la pile montre d’abord ce qui bloque");
    pill.list_stack(true);
    let titles: Vec<String> = cards(&pill).into_iter().map(|(title, ..)| title).collect();
    assert_eq!(titles, ["Le troisième", "Le deuxième", "Le premier"]);
}

#[test]
fn the_duration_is_his_choice_and_an_hour_otherwise() {
    let minutes = |value: Option<Value>| {
        set_keep(value.as_ref());
        let read = keep_ms() / MINUTE_MS;
        set_keep(None);
        read
    };
    assert_eq!(minutes(Some(json!(60))), 60);
    for unreadable in [None, Some(Value::Null), Some(json!("une heure")), Some(json!(0)), Some(json!(-5)), Some(json!(1_000_000))] {
        assert_eq!(minutes(unreadable.clone()), KEEP_MINUTES, "{unreadable:?}");
    }
}

#[test]
fn later_on_his_own_question_keeps_it_counted() {
    let mut pill = Pill::default();
    let mut question = super::super::questions::parse(&json!({ "question": "Qui parle ?", "choices": ["Paul", "Julie"] }), "c-alfred", "Alfred", now_ms()).unwrap();
    question.own = Some(super::super::voices::Own::Keep { meeting: "m1".into(), at: crate::meetings::identity::Moment { start: 0, end: 1, track: None }, name: "Paul".into() });
    pill.enqueue(question.clone()).unwrap();
    pill.close(Surface::Question);
    assert_eq!((pill.count(), pill.shown().is_none(), pill.queue.len()), (1, true, 1));
    pill.pop_due();
    assert!(!pill.stack.open, "elle ne ressort pas seule");
    pill.open_stack(None);
    pill.close_card(&question.id);
    assert_eq!(pill.count(), 1, "× la range encore");
    pill.open_stack(None);
    pill.list_stack(true);
    pill.close_card(&question.id);
    assert_eq!(pill.count(), 0, "dans la liste, il l’écarte");
}

#[test]
fn an_unreadable_setting_falls_back_to_the_previous_resume() {
    let (state, _dir) = test_state();
    let db = state.app_db.lock().unwrap();
    let mut pill = Pill::default();
    // La reprise d’avant ne rend que ce que la cloche garde.
    let id = pill.announce_from("run", contents::of_text("agent:mails", "Mails", "Mail de Paul", MAIL));
    pill.told(Report { content: Some(id.clone()), asked_to_see: true, ..Report::of("agent:mails", MAIL) });
    pill.mark_carded();
    for known in &pill.contents {
        contents::write(&db, known).unwrap();
    }
    for text in [None, Some("{cassé")] {
        if let Some(text) = text {
            db.execute("INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)", params![CARDS_SETTING, text]).unwrap();
        }
        let mut again = Pill::default();
        restore(&db, &mut again).unwrap();
        assert_eq!((again.count(), again.news()[0].content.clone()), (1, Some(id.clone())), "{text:?}");
    }
}

#[test]
fn a_card_whose_content_and_text_are_gone_is_dropped() {
    let (state, _dir) = test_state();
    let db = state.app_db.lock().unwrap();
    let saved = json!([{ "conversation": "c1", "text": "", "content": "content:parti", "at": now_ms(), "opened": true },
        { "conversation": "c1", "text": "Le texte reste.", "content": "content:parti2", "at": now_ms(), "opened": true }]);
    crate::kernel::app_db::set_setting(&db, CARDS_SETTING, &saved).unwrap();
    let mut pill = Pill::default();
    restore(&db, &mut pill).unwrap();
    assert_eq!(cards(&pill), one("Le texte reste.", true, true));
}

/// Un tour « en cours » dans la base vient de l’arrêt : une panne, une seule fois.
#[test]
fn a_turn_cut_by_the_shutdown_gives_one_breakdown() {
    let (state, _dir) = test_state();
    let db = state.app_db.lock().unwrap();
    crate::kernel::app_db::set_setting(&db, "space.last", &Value::String("/espace".into())).unwrap();
    let keep = |id: &str, turn: &str, status: &str, extra: Value| {
        let mut header = json!({ "id": id, "lastStatus": status });
        header.as_object_mut().unwrap().extend(extra.as_object().cloned().unwrap_or_default());
        let data = json!({ "id": id, "turns": [{ "id": turn, "status": status, "user": { "text": "Trie mes mails" } }] });
        db.execute(
            "INSERT INTO conversations (id, space, updated_at, data, header) VALUES (?1, '/espace', ?2, ?3, ?4)",
            params![id, id, data.to_string(), header.to_string()],
        )
        .unwrap();
    };
    keep("direct", "t1", "running", json!({}));
    keep("fini", "t1", "done", json!({}));
    keep("arretee", "t1", "cancelled", json!({}));
    keep("auto-9", "t1", "running", json!({}));
    keep("delegue", "t1", "running", json!({ "parent": "direct" }));
    keep("mission", "mission-1", "running", json!({}));
    keep("archivee", "t1", "running", json!({ "archived": true }));
    let cut = cut_turns(&db, crate::agents::conversations::running(&db, "/espace").unwrap()).unwrap();
    assert_eq!(cut.len(), 1);
    assert_eq!((cut[0].conversation.as_str(), cut[0].failed, cut[0].title.as_deref()), ("direct", true, Some("Travail arrêté par le redémarrage")));
    assert_eq!(cut[0].reminder.as_ref().and_then(|reminder| reminder.request.clone()).as_deref(), Some("Trie mes mails."));
    assert!(cut_turns(&db, crate::agents::conversations::running(&db, "/espace").unwrap()).unwrap().is_empty(), "une seule fois");
}

/// Le redémarrage du gardien (AP-185) ne ferme rien : la base est reprise telle qu’elle est sur le disque. Ce qui
/// attendait, la conversation et sa question sont là, et le tour coupé se dit comme après une fermeture.
#[test]
fn a_forced_restart_finds_cards_conversations_and_the_cut_turn() {
    let (state, dir) = test_state();
    let mut pill = Pill::default();
    broken(&mut pill, "Relevé en panne");
    let db = state.app_db.lock().unwrap();
    for known in &pill.contents {
        contents::write(&db, known).unwrap();
    }
    pill.mark_carded();
    crate::kernel::app_db::set_setting(&db, CARDS_SETTING, &pill.saved_cards()).unwrap();
    crate::kernel::app_db::set_setting(&db, "space.last", &Value::String("/espace".into())).unwrap();
    let data = json!({ "id": "c1", "turns": [{ "id": "t1", "status": "running", "user": { "text": "Trie mes mails" }, "questions": [{ "id": "q1" }] }] });
    db.execute(
        "INSERT INTO conversations (id, space, updated_at, data, header) VALUES ('c1', '/espace', 'u', ?1, ?2)",
        params![data.to_string(), json!({ "id": "c1", "lastStatus": "running" }).to_string()],
    )
    .unwrap();

    // La copie des fichiers pendant que la base est ouverte : ce qu’un arrêt brutal laisse.
    let after = dir.path().join("apres");
    std::fs::create_dir_all(&after).unwrap();
    for entry in std::fs::read_dir(dir.path().join("alfred")).unwrap().map(Result::unwrap) {
        if entry.file_name().to_string_lossy().starts_with("alfred.sqlite") {
            std::fs::copy(entry.path(), after.join(entry.file_name())).unwrap();
        }
    }
    let (again, _) = crate::entry::assembly::open_database(&after.join("alfred.sqlite")).unwrap();
    let mut back = Pill::default();
    restore(&again, &mut back).unwrap();
    assert_eq!(cards(&back), cards(&pill));
    let kept: String = again.query_row("SELECT data FROM conversations WHERE id = 'c1'", [], |row| row.get(0)).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&kept).unwrap(), data);
    let cut = cut_turns(&again, crate::agents::conversations::running(&again, "/espace").unwrap()).unwrap();
    assert_eq!(cut.len(), 1);
    assert_eq!(cut[0].conversation, "c1");
}
