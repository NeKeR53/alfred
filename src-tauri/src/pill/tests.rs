


use super::*;

fn plain(conversation: &str, text: &str) -> Report {
    Report::of(conversation, text)
}

fn question(args: Value, conversation: &str) -> Question {
    questions::parse(&args, conversation, "Alfred", now_ms()).unwrap()
}

fn tickets() -> Question {
    question(
        json!({
            "question": "Je lance le premier ?",
            "items": [
                { "title": "PRJ-412" },
                { "title": "PRJ-415", "show": { "label": "Mail à Paul", "body": "Bonjour Paul", "action": { "label": "Envoyer", "done": "Envoyé à Paul" } } },
            ],
            "actions": [{ "id": "go", "label": "Lance le 1", "primary": true }],
        }),
        "c1",
    )
}

#[test]
fn one_question_at_a_time_the_others_wait() {
    let mut pill = Pill::default();
    assert_eq!(pill.windows(), (false, false), "rien à dire : il ne reste que l’icône");
    let first = tickets();
    let second = question(json!({ "question": "Et celui-ci ?", "actions": ["Oui"] }), "c2");
    assert_eq!(pill.enqueue(first.clone()).unwrap(), 1);
    assert_eq!(pill.enqueue(second.clone()).unwrap(), 2);
    let view = pill.view("Alt+Space");
    assert_eq!(view.question.as_ref().unwrap().id, first.id);
    assert_eq!(view.pending, 1, "« +1 » dans la pastille");
    // Le menu de gauche compte les questions par conversation (AP-6).
    let waiting = |pill: &Pill| pill.view("").waiting.into_iter().map(|asked| asked.conversation).collect::<Vec<_>>();
    assert_eq!(waiting(&pill), ["c1", "c2"]);
    assert_eq!(pill.windows(), (true, false));

    // Échap : la question attend dans la pile, et l’icône la compte ; elle revient au prochain raccourci.
    pill.dismiss();
    assert!(pill.view("").question.is_none());
    assert_eq!(pill.windows(), (false, false));
    assert_eq!((pill.look(false, false, false), pill.count()), (icon::Look::Rest, 2));
    assert_eq!(pill.queue.len(), 2);
    pill.start_listening();
    assert!(pill.view("").question.is_none(), "rangée, elle ne ressort pas seule");
    pill.phase = Phase::Closed;
    pill.open_stack(None);
    assert_eq!(pill.view("").question.unwrap().id, first.id);

    // Répondre fait partir la réponse ; la question suivante s’affiche pendant l’envoi.
    let effect = pill.answer(&first.id, Answer::Item("2".into()));
    assert!(matches!(&effect, Effect::Send { conversation: Some(c), question: Some(q), .. } if c == "c1" && *q == first.id));
    assert_eq!(pill.view("").question.unwrap().id, second.id);
    assert_eq!(pill.view("").pending, 0);
    assert_eq!(waiting(&pill), ["c2"], "une question en cours d’envoi n’attend plus");
    pill.delivered(&first.id, true);
    assert_eq!(pill.queue.len(), 1);
}

/// AP-64 : la réponse à la question d’un autre agent le fait travailler, lui ; la barre d’Alfred attend.
#[test]
fn alfred_does_not_think_while_another_agent_works() {
    let mut pill = Pill::default();
    let asked = question(json!({ "question": "Lequel ?", "choices": ["A", "B"] }), "fil-mails");
    pill.enqueue(asked.clone()).unwrap();
    pill.answer(&asked.id, Answer::Choice("1".into()));
    assert!(pill.hand_over());
    assert_eq!(pill.phase, Phase::Closed);
    pill.settle_stack();
    assert_eq!(pill.windows(), (false, false), "rien à montrer");
    pill.delivered(&asked.id, true);
    pill.reported("fil-mails", "mails", "Mails", "C’est trié.", now_ms(), None);
    pill.next_report();
    assert!(
        matches!(&pill.phase, Phase::Report { report } if report.text == "C’est trié." && report.agent.as_ref().is_some_and(|agent| agent.name == "Mails")),
        "sa réponse se montre à son nom"
    );
    // Une dictée commencée entre-temps garde la place.
    pill.start_listening();
    assert!(!pill.hand_over());
    assert_eq!(pill.phase, Phase::Listening);
}

#[test]
fn the_agent_who_asked_is_the_one_who_works() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(&dir.path().join("donnees")).unwrap();
    let leader = |conversation: &str| other_leader(&state, conversation).map(|(id, _)| id);
    assert_eq!(leader("fil-alfred"), None);
    assert_eq!(leader("agent:alfred"), None);
    assert_eq!(leader("agent:mails").as_deref(), Some("mails"));
    state
        .app_db
        .lock()
        .unwrap()
        .execute("INSERT INTO agent_bindings (conversation, agent) VALUES ('fil-mails', 'mails')", [])
        .unwrap();
    assert_eq!(leader("fil-mails").as_deref(), Some("mails"));
}

/// AP-91 : les mots restent ; « → Mails » quand l’aiguilleur confie seul ; une correction fait suivre la flèche.
#[test]
fn the_arrow_names_who_has_the_request_and_follows_a_correction() {
    let shown = |pill: &Pill| pill.view("").sent.map(|sent| (sent.text, sent.agent));
    let words = |agent: Option<&str>| Some(("Quand est mon rendez-vous ?".to_string(), agent.map(str::to_string)));
    let text = "Quand est mon rendez-vous ?";
    let asked = || {
        let mut pill = Pill::default();
        pill.start_listening();
        pill.route(text);
        pill
    };
    // Sans certitude : les mots seuls, Alfred réfléchit ; il confie, ce n’est pas une correction.
    let mut pill = asked();
    assert_eq!((shown(&pill), pill.phase.clone()), (words(None), Phase::Thinking));
    assert!(!pill.follow(text, "agenda", "Agenda"));
    assert_eq!(shown(&pill), words(None), "jamais de flèche dans le doute");
    pill.hand_over();
    assert_eq!(shown(&pill), None);

    // Confiée seule à Mails : la barre d’Alfred se repose. Un accord demandé par Mails garde la flèche.
    let mut pill = asked();
    let generation = pill.generation;
    pill.hand_to(generation, text, "mails", "Mails");
    assert_eq!((shown(&pill), pill.phase.clone()), (words(Some("Mails")), Phase::Closed));
    assert!(pill.mirrors("accord", true), "la pastille travaille à sa demande");
    // Mails la rend : Alfred la reprend, puis la confie à Agenda.
    pill.give_back(generation, text);
    assert_eq!((shown(&pill), pill.phase.clone()), (words(None), Phase::Thinking));
    assert!(pill.follow(text, "agenda", "Agenda"));
    assert!(!pill.follow(text, "agenda", "Agenda"), "une relance ne change rien");
    pill.hand_over();
    pill.alfred_done(generation);
    assert_eq!(shown(&pill), words(Some("Agenda")));
    // Deux agents : plus de certitude, plus de flèche ; un seul encore au travail : c’est lui.
    pill.follow(text, "mails", "Mails");
    assert_eq!(shown(&pill), words(None));
    assert!(!pill.agent_works("mails", false), "pas encore commencé");
    pill.agent_works("mails", true);
    assert!(pill.agent_works("mails", false));
    assert_eq!(shown(&pill), words(Some("Agenda")));
    pill.agent_works("agenda", true);
    assert!(pill.agent_works("agenda", false));
    assert_eq!(shown(&pill), None, "fini : rien ne reste");

    // `learned_correct` : la demande repart vers Agenda ; la réponse de Mails, arrêté, n’efface pas la flèche.
    let mut pill = asked();
    let generation = pill.generation;
    pill.hand_to(generation, text, "mails", "Mails");
    pill.hand_to(generation, text, "agenda", "Agenda");
    assert!(!pill.settle("mails"));
    assert_eq!(shown(&pill), words(Some("Agenda")));
    // Échap, ou une nouvelle demande, l’efface ; une correction n’interrompt pas une dictée.
    pill.dismiss();
    assert_eq!(shown(&pill), None);
    pill.start_listening();
    pill.hand_to(pill.generation, text, "agenda", "Agenda");
    assert_eq!((shown(&pill), pill.phase.clone()), (None, Phase::Listening));
}

/// AP-61 : « Fermer » sur un message ne ferme que lui ; Échap ferme tout ce qui est ouvert.
#[test]
fn closing_a_message_leaves_the_rest() {
    let mut pill = Pill::default();
    pill.start_listening();
    pill.route("");
    assert!(matches!(pill.phase, Phase::Reply { .. }), "rien entendu");
    pill.close(Surface::Message);
    assert_eq!((pill.phase.clone(), pill.windows()), (Phase::Closed, (false, false)));

    // Une question fermée pendant la réflexion : elle attend, et la réponse paraît quand même.
    pill.start_listening();
    pill.route("Trie mes tickets");
    let generation = pill.generation;
    pill.enqueue(question(json!({ "question": "Lesquels ?", "actions": ["Oui"] }), "c2")).unwrap();
    pill.close(Surface::Question);
    assert!(pill.view("").question.is_none());
    assert_eq!(pill.view("").waiting.len(), 1);
    assert_eq!(pill.phase, Phase::Thinking);
    pill.close(Surface::Message);
    assert_eq!(pill.phase, Phase::Thinking, "fermer un message n’arrête pas une réflexion");
    pill.replied(generation, "pastille-1", "C’est trié.", now_ms(), None);
    assert_eq!(pill.phase, Phase::Reply { text: "C’est trié.".into(), reminder: None });
    pill.dismiss();
    assert_eq!((pill.phase.clone(), pill.windows()), (Phase::Closed, (false, false)));
}

/// AP-103 : l’icône seule dit où en est Alfred. Quand il réfléchit, rien d’autre ne se montre.
#[test]
fn the_icon_alone_says_that_alfred_works() {
    let mut pill = Pill::default();
    assert_eq!(pill.look(false, false, false), icon::Look::Rest);
    assert_eq!(pill.look(false, false, true), icon::Look::Muted);
    assert_eq!(pill.look(false, true, true), icon::Look::Listening);
    assert_eq!(pill.look(true, true, true), icon::Look::Working);
    pill.start_listening();
    assert_eq!(pill.windows(), (true, false));
    pill.route("Trie mes tickets");
    assert_eq!((pill.phase.clone(), pill.windows()), (Phase::Thinking, (false, false)));
    assert_eq!(pill.look(false, false, false), icon::Look::Rest, "Laya lit : Alfred ne réfléchit pas (AP-120)");
    // Confiée à Mails : il le dit une fois, puis se repose. Le survol dit encore qui s’en occupe (AP-115).
    pill.hand_to(pill.generation, "Trie mes tickets", "mails", "Mails");
    assert_eq!((pill.windows(), pill.passing()), ((true, false), Some((Passing::Sent, BRIEF_MS))));
    pill.pass(Passing::Sent);
    assert_eq!((pill.windows(), pill.passing()), ((false, false), None));
    assert_eq!(pill.look(false, false, false), icon::Look::Rest);
    assert!(pill.point(true, false) && pill.windows().0);
}

/// AP-130, AP-145 : ce qui attend une action se dit un instant, puis l’icône le compte ; un clic ouvre la pile.
#[test]
fn news_waits_in_the_icon_until_it_is_read() {
    let mut pill = Pill::default();
    for (conversation, text) in [("c1", "Le rapport part ?"), ("c2", "Je trie les mails ?")] {
        pill.told(Report { asks: true, ..Report::of(conversation, text) });
        pill.next_report();
        assert!(matches!(&pill.phase, Phase::Report { report } if report.text == text), "chacune se dit");
        assert_eq!(pill.passing(), Some((Passing::News, news::NEWS_MS)));
        pill.pass(Passing::News);
    }
    assert_eq!((pill.windows(), pill.look(true, false, false), pill.count()), ((false, false), icon::Look::Working, 2));
    // Le survol dit qu’elles attendent, un clic montre la dernière devant, et les agents dessous.
    assert!(pill.point(true, false) && pill.windows().0);
    pill.press();
    assert!(pill.view("").agents && pill.passing().is_none() && !pill.hover);
    // Lue dans Alfred, l’autre n’attend plus.
    assert!(pill.seen("c1", None));
    assert_eq!(pill.count(), 1, "celle de devant reste tant que la pile est ouverte");
    pill.press();
    assert_eq!((pill.windows(), pill.count()), ((false, false), 1), "l’autre attend encore son geste");
    assert!(pill.seen("c2", None));
    assert_eq!(pill.count(), 0);

    // Une phrase à l’écran : le clic ouvre sa carte. Une panne ne part pas en étant vue.
    pill.failed(pill.generation, None, "Service injoignable.", None);
    pill.press();
    assert!(pill.phase == Phase::Closed && pill.stack.open && pill.news()[0].failed);
    pill.press();
    assert_eq!(pill.count(), 1);
    let id = pill.news()[0].stamp.id.clone();
    assert_eq!(pill.close_card(&id), Effect::None);
    // Une réponse rentrée se retrouve, une fois.
    pill.start_listening();
    pill.route("Quelle heure ?");
    pill.replied(pill.generation, "p", "Il est 18 h.", now_ms(), None);
    pill.pass(Passing::Message);
    assert_eq!((pill.look(false, false, false), pill.count()), (icon::Look::Rest, 0), "lue ou non, une réponse n’insiste pas");
    pill.press();
    assert_eq!(pill.phase, Phase::Reply { text: "Il est 18 h.".into(), reminder: None });
    pill.press();
    pill.press();
    assert_eq!((pill.phase.clone(), pill.shows_agents()), (Phase::Closed, true), "rien à dire : ses agents");
}

/// AP-130 : une nouvelle qui attend se dit cinq secondes ; puis elle attend dans la pile, comptée. Une question (AP-150),
/// elle, s’ouvre et reste.
#[test]
fn what_asks_is_said_then_counted() {
    let mut pill = Pill::default();
    pill.told(Report { asks: true, ..Report::of("c1", "Je publie la page ?") });
    assert!(pill.report("c2", "Trois mails triés.", false));
    pill.next_report();
    assert!(matches!(&pill.phase, Phase::Report { report } if report.asks && report.conversation == "c1"), "dite seule");
    assert_eq!(pill.passing(), Some((Passing::News, news::NEWS_MS)));
    let mut cards = Pill::default();
    cards.enqueue(tickets()).unwrap();
    assert_eq!((cards.passing(), cards.windows().0), (None, true));
    assert!(cards.view("").stack.is_some() && cards.view("").question.is_some(), "sans clic, et elle reste");
    cards.press();
    assert_eq!((cards.windows().0, cards.count()), (false, 1), "un clic la range");
    // Rien à montrer : l’app prévient elle-même.
    assert!(!pill.report("c3", "   ", false));
}

/// Une conversation effacée ne demande plus rien et n’a plus de nouvelle simple ; les autres restent.
#[test]
fn a_deleted_conversation_leaves_the_pill() {
    let mut pill = Pill::default();
    pill.enqueue(question(json!({ "question": "Lesquels ?", "actions": ["Oui"] }), "c1")).unwrap();
    pill.enqueue(question(json!({ "question": "Et là ?", "actions": ["Oui"] }), "c2")).unwrap();
    pill.report("c3", "Trois mails triés.", false);
    pill.keep(Phase::Failed { message: "Service injoignable.".into(), conversation: Some("c3".into()) });
    assert!(pill.forget_source("c1") && pill.forget_source("c3") && !pill.forget_source("c1"));
    assert_eq!(pill.queue.iter().map(|question| question.conversation.as_str()).collect::<Vec<_>>(), ["c2"]);
    assert!(pill.reports.is_empty() && pill.unread.is_empty());
    // À l’écran, elle se ferme.
    let mut pill = Pill::default();
    pill.report("c3", "Trois mails triés.", false);
    pill.next_report();
    assert!(pill.forget_source("c3") && pill.phase == Phase::Closed);
}

/// AP-121 : un compte rendu porte le nom de l’agent qui a travaillé, jamais un titre de conversation.
#[test]
fn a_report_carries_the_name_of_its_agent() {
    let mut pill = Pill::default();
    let courrier = activities::Worker { id: "courrier".into(), name: "Courrier".into(), icon: None };
    assert!(pill.report_by("fil-courrier", "Trois mails triés.", false, false, Some(courrier), None));
    assert!(pill.next_report());
    let Phase::Report { report } = &pill.phase else { panic!("un compte rendu") };
    assert_eq!(report.agent.as_ref().map(|agent| agent.name.as_str()), Some("Courrier"));
    assert_eq!((report.title.as_deref(), report.conversation.as_str()), (None, "fil-courrier"));
}

fn about(subject: &str) -> subject::Reminder {
    subject::Reminder::of(subject)
}

fn subject_of(report: &Report) -> Option<&str> {
    report.reminder.as_ref().map(|reminder| reminder.subject.as_str())
}

/// AP-143 : le fil d’Alfred est unique. La réponse à une demande n’y efface pas celle d’une autre ; la suite d’une
/// même demande la remplace.
#[test]
fn one_answer_replaces_only_its_own_subject() {
    let mut pill = Pill::default();
    for (subject, text) in [("Icônes", "Une image."), ("Chargeur", "Dans le panier."), ("Icônes", "Trois images.")] {
        assert!(pill.report_by("fil", text, false, false, None, Some(about(subject))));
    }
    let kept: Vec<_> = pill.reports.iter().map(|report| (subject_of(report), report.text.as_str())).collect();
    assert_eq!(kept, [(Some("Chargeur"), "Dans le panier."), (Some("Icônes"), "Trois images.")]);
    // Ensemble, chaque ligne dit son sujet.
    assert!(pill.next_report());
    let Phase::Report { report } = &pill.phase else { panic!("une nouvelle") };
    assert_eq!((subject_of(report), report.text.as_str()), (None, "- Chargeur : Dans le panier.\n- Icônes : Trois images."));
}

/// AP-143 : la réponse garde son sujet, et sa ligne cachée ne se montre jamais. Une réponse longue avec un sujet ne
/// met plus la demande entière en titre.
#[test]
fn an_answer_carries_its_subject_to_the_pill() {
    let mut pill = Pill::default();
    pill.start_listening();
    pill.route("Quelle heure à Tokyo ?");
    pill.replied(pill.generation, "p", "<!-- sujet : Heure à Tokyo -->\nIl est 18 h.", now_ms(), None);
    assert_eq!(pill.phase, Phase::Reply { text: "Il est 18 h.".into(), reminder: Some(about("Heure à Tokyo")) });
    pill.pass(Passing::Message);
    pill.press();
    assert_eq!(pill.phase, Phase::Reply { text: "Il est 18 h.".into(), reminder: Some(about("Heure à Tokyo")) }, "rappelée avec son sujet");
    // Arrivée pendant qu’il dicte : elle attend, avec son sujet.
    pill.start_listening();
    let past = pill.generation;
    pill.start_listening();
    pill.replied(past, "p", "Fini.", now_ms(), Some(about("Devis")));
    assert_eq!(pill.reports.back().and_then(subject_of), Some("Devis"));
    pill.route("Donne le détail du chargeur, avec les prix et les délais.");
    pill.replied(pill.generation, "p", &"mot ".repeat(60), now_ms(), Some(about("Chargeur du Mac")));
    // La barre la dit, avec son sujet.
    let Phase::Report { report } = &pill.phase else { panic!("{:?}", pill.phase) };
    assert_eq!((report.title.as_deref(), subject_of(report)), (None, Some("Chargeur du Mac")));
}

/// File : des nouvelles qui attendent ensemble se disent en une fois, et aucune ne manque (AP-116).
#[test]
fn no_news_is_lost_or_said_twice() {
    let mut pill = Pill::default();
    for rank in 0..25 {
        pill.report(&format!("c{rank}"), &format!("Nouvelle {rank}"), false);
    }
    assert!(pill.next_report());
    let Phase::Report { report } = pill.phase.clone() else { panic!("une nouvelle") };
    assert_eq!(report.title.as_deref(), Some("25 nouvelles"));
    assert_eq!(report.text, (0..25).map(|rank| format!("- Nouvelle {rank}")).collect::<Vec<_>>().join("\n"), "toutes, dans l’ordre");
    assert_eq!(pill.count(), 0, "une information ne se compte pas (AP-145)");
    pill.pass(Passing::News);
    assert!(!pill.next_report(), "dites une fois");
    assert!(pill.news().is_empty(), "et ne fait aucune carte");
}

/// File : une nouvelle arrivée pendant qu’il parle, écrit, attend ou répond en réunion paraît après (AP-116) ; celle
/// qui s’affichait quand il commence ne revient pas (AP-145).
#[test]
fn news_never_interrupts_and_is_never_cut() {
    let busy: [fn(&mut Pill); 4] = [
        |pill| pill.start_listening(),
        |pill| pill.start_typing(),
        |pill| pill.phase = Phase::Thinking,
        |pill| pill.phase = Phase::Meeting { view: meeting::View::default() },
    ];
    for begin in busy {
        let mut pill = Pill::default();
        begin(&mut pill);
        let doing = pill.phase.clone();
        pill.report("c1", "Le rapport est prêt.", false);
        pill.next_report();
        assert_eq!(pill.phase, doing, "rien ne coupe {doing:?}");
        pill.phase = Phase::Closed;
        pill.next_report();
        assert!(matches!(pill.phase, Phase::Report { .. }), "elle paraît après {doing:?}");
    }
    for begin in &busy[..2] {
        let mut pill = Pill::default();
        pill.report("c1", "Le rapport est prêt.", false);
        pill.next_report();
        begin(&mut pill);
        pill.dismiss();
        assert!(!pill.next_report() && pill.count() == 0, "dite, elle ne revient pas (AP-145)");
    }
}

/// AP-103 : au repos, le clic montre les agents ; le survol n’ouvre rien si Alfred n’a rien à dire.
/// AP-120 : l’anneau d’Alfred ne part que quand Alfred prend vraiment la demande.
#[test]
fn the_ring_turns_only_once_alfred_has_the_request() {
    let turns = |pill: &Pill| {
        assert_eq!(pill.view("").thinks, pill.look(false, false, false) == icon::Look::Working);
        pill.view("").thinks
    };
    let asked = || {
        let mut pill = Pill::default();
        pill.start_listening();
        pill.route("Trie mes tickets");
        pill
    };
    // Laya hésite : Alfred la prend, une seule fois. Il confie : il attend, au repos.
    let mut pill = asked();
    let generation = pill.generation;
    assert!(!turns(&pill));
    assert!(pill.takes(generation) && turns(&pill));
    assert!(!pill.takes(generation), "rien à redessiner");
    assert!(pill.entrusts() && !turns(&pill));
    // Laya confie : jamais un tour d’anneau. L’agent la rend : Alfred la prend.
    let mut pill = asked();
    pill.hand_to(generation, "Trie mes tickets", "mails", "Mails");
    assert!(!pill.takes(generation) && !turns(&pill));
    pill.give_back(generation, "Trie mes tickets");
    assert!(turns(&pill));
    // Une autre demande est partie depuis : l’ancienne n’allume rien.
    pill.start_listening();
    assert!(!turns(&pill));
    pill.route("Et mes mails ?");
    assert!(!pill.takes(generation) && !turns(&pill));

    // Un geste : la réponse part à l’agent qui demandait, Alfred ne bouge pas.
    let mut pill = Pill::default();
    let asked = question(json!({ "question": "Quel jour ?", "choices": ["Mardi", "Jeudi"] }), "fil-agenda");
    pill.enqueue(asked.clone()).unwrap();
    pill.answer(&asked.id, Answer::Choice(asked.choices[1].id.clone()));
    assert_eq!((pill.phase.clone(), turns(&pill)), (Phase::Thinking, false));
}

#[test]
fn a_click_at_rest_shows_the_agents_and_any_word_takes_their_place() {
    let mut pill = Pill::default();
    assert!(!pill.point(true, false) && !pill.windows().0);
    assert!(pill.point(true, true) && pill.windows().0);
    pill.press();
    assert!(pill.shows_agents() && !pill.hover);
    pill.press();
    assert_eq!(pill.windows(), (false, false));
    pill.press();
    pill.enqueue(tickets()).unwrap();
    assert!(!pill.shows_agents(), "la question passe devant");
    assert!(pill.stack.open && pill.shown().is_some(), "sans aucun clic");
    pill.press();
    assert_eq!((pill.windows(), pill.count()), ((false, false), 1), "un clic la range");
    pill.press();
    assert!(pill.stack.open && pill.shown().is_some(), "un autre la retrouve");
    pill.press();
    pill.start_listening();
    assert_eq!(pill.agents, Agents::Closed);
}

/// AP-104 : le geste part au oui. Irréversible, il attend que ce soit fait ; refusé, l’objet revient avec la raison.
#[test]
fn the_gesture_plays_at_the_yes_or_waits_for_an_irreversible_action() {
    let mut pill = Pill::default();
    let price = json!({ "kind": "change", "caption": "Devis Fournier", "before": "14 200 €", "after": "12 400 €", "done": "Devis changé" });
    let ask = |object: &Value| question(json!({ "question": "Je change le prix ?", "object": object, "actions": [{ "id": "y", "label": "Changer", "primary": true }, { "id": "n", "label": "Plus tard" }] }), "c1");
    let asked = ask(&price);
    assert!(matches!(&asked.sheet, Some(questions::Sheet::Change { after, .. }) if after == "12 400 €"));
    pill.enqueue(asked.clone()).unwrap();
    pill.answer(&asked.id, Answer::Action { id: "y".into(), item: None });
    assert_eq!(pill.view("").done, Some(Done { id: asked.id.clone(), text: Some("Devis changé".into()) }), "sans attendre l’agent");
    assert_eq!(pill.passing(), Some((Passing::Done, BRIEF_MS)));
    pill.failed(pill.generation, Some(&asked.id), "Le devis est fermé.", None);
    assert_eq!((pill.done.clone(), pill.shown().map(|shown| shown.id.clone())), (None, Some(asked.id.clone())));
    pill.answer(&asked.id, Answer::Action { id: "n".into(), item: None });
    assert_eq!(pill.done, None, "« Plus tard » n’est pas un oui");

    let publish = json!({ "question": "Je publie ?", "items": [{ "title": "Annonce", "show": { "label": "Annonce", "body": "Texte", "action": { "label": "Publier", "irreversible": true, "done": "Publié" } } }] });
    for finished in [true, false] {
        let mut pill = Pill::default();
        let asked = question(publish.clone(), "c1");
        assert!(matches!(asked.sheet, Some(questions::Sheet::Confirm { .. })));
        pill.enqueue(asked.clone()).unwrap();
        assert!(pill.preview.is_none(), "l’action proposée tient dans la bulle");
        pill.approve(&asked.id, "1");
        assert_eq!(pill.done, None, "pas avant que ce soit fait");
        pill.delivered(&asked.id, finished);
        assert_eq!(pill.done.is_some(), finished);
    }
}

/// « Voir » ouvre la pile sur une question fermée par Échap ; arrêter une réponse retire les siennes.
#[test]
fn a_hidden_question_comes_back_and_a_stopped_answer_takes_its_questions_away() {
    let mut pill = Pill::default();
    let (first, second) = (tickets(), question(json!({ "question": "Et celui-ci ?", "actions": ["Oui"] }), "c2"));
    pill.enqueue(first.clone()).unwrap();
    pill.enqueue(second.clone()).unwrap();
    pill.dismiss();
    assert!(pill.view("").question.is_none());
    pill.reveal(&second.id).unwrap();
    assert_eq!(pill.view("").question.unwrap().id, second.id);
    assert!(pill.windows().0, "la fenêtre revient");
    assert!(!pill.withdraw("c2", second.asked_at + 1), "posée avant la réponse arrêtée : elle attend toujours");
    assert!(pill.withdraw("c2", second.asked_at));
    assert_eq!(pill.view("").waiting.len(), 1);
    assert!(pill.reveal(&second.id).is_err());
}

/// AP-71 : après un appui court, seul le second appui envoie ; sans parole, le micro se ferme sans rien envoyer.
#[test]
fn a_short_press_waits_for_the_second_one_and_closes_when_nobody_speaks() {
    use crate::voice::api::vad::tests::{noise, voice};
    let config = || Endpointing { idle_ms: NO_SPEECH_MS, ..live::Settings::default().endpointing() };
    let mut seed = 7;
    let mut vad = Endpointer::new(config());
    assert_eq!(silence_verdict(&vad.push(&noise(400, 0.003, &mut seed))), Silence::Wait);
    assert_eq!(silence_verdict(&vad.push(&voice(1_500, &mut seed))), Silence::Spoken, "le micro reste à l’utilisateur");
    let mut vad = Endpointer::new(config());
    assert_eq!(silence_verdict(&vad.push(&noise(NO_SPEECH_MS as usize + 100, 0.003, &mut seed))), Silence::Close);

    let mut pill = Pill::default();
    pill.start_listening();
    assert!(!pill.close_unheard(pill.generation), "touche tenue : rien ne se ferme");
    pill.keep_listening();
    assert!(!pill.close_unheard(pill.generation - 1), "une dictée plus ancienne ne ferme pas la nouvelle");
    assert!(pill.close_unheard(pill.generation));
    assert_eq!(pill.phase, Phase::Closed);
}

/// Une seconde dictée commence pendant la transcription de la première : les mots partent, le micro reste montré,
/// et la réponse de la première ne remplace pas la seconde.
#[test]
fn words_transcribed_late_do_not_take_the_place_of_a_new_dictation() {
    let mut pill = Pill::default();
    pill.start_listening();
    let first = pill.generation;
    pill.phase = Phase::Thinking;
    pill.start_listening();
    let (effect, newer) = pill.route_said("ouvre le suivi", None, first);
    assert!(newer && matches!(&effect, Effect::Send { text, .. } if text == "ouvre le suivi"), "{effect:?}");
    assert_eq!(pill.phase, Phase::Listening);
    pill.replied(first, "c1", "C’est ouvert.", now_ms(), None);
    assert_eq!(pill.phase, Phase::Listening);
    assert_eq!(pill.route_said("", None, first), (Effect::None, true));
    assert_eq!(pill.phase, Phase::Listening);
    // Sans rien de nouveau, comme avant.
    let current = pill.generation;
    assert!(!pill.route_said("ouvre le suivi", None, current).1);
    assert_eq!(pill.phase, Phase::Thinking);
}

#[test]
fn a_hands_free_dictation_lasts_while_it_listens() {
    let mut pill = Pill::default();
    pill.keep_listening();
    assert!(!pill.is_hands_free(), "le micro n’est pas ouvert");
    pill.start_listening();
    assert!(!pill.view("").hands_free, "touche tenue");
    pill.keep_listening();
    assert!(pill.view("").hands_free);
    // Une panne, Échap ou une nouvelle dictée la finissent.
    pill.failed(pill.generation, None, "Micro refusé.", None);
    assert!(!pill.view("").hands_free);
    pill.start_listening();
    assert!(!pill.view("").hands_free);
}

#[test]
fn a_failed_delivery_brings_the_question_back() {
    let mut pill = Pill::default();
    let asked = tickets();
    pill.enqueue(asked.clone()).unwrap();
    let effect = pill.answer(&asked.id, Answer::Action { id: "go".into(), item: None });
    assert!(matches!(effect, Effect::Send { .. }));
    assert!(pill.shown().is_none());
    pill.failed(pill.generation, Some(&asked.id), "L’interface d’Alfred n’a pas répondu.", None);
    assert_eq!(pill.shown().unwrap().id, asked.id, "une erreur n’est jamais une absence");
    assert!(matches!(&pill.phase, Phase::Failed { message, .. } if message.contains("n’a pas répondu")));
}

/// AP-145 : un envoi raté garde la carte, le dit, et la note écrite reste.
#[test]
fn a_failed_send_keeps_the_card_and_the_note() {
    let mut pill = Pill::default();
    let asked = tickets();
    pill.enqueue(asked.clone()).unwrap();
    pill.queue[0].note = Some("Plus petites.".into());
    pill.answer(&asked.id, Answer::Action { id: "go".into(), item: None });
    pill.release(&asked.id);
    let shown = pill.shown().unwrap();
    assert_eq!(shown.note.as_deref(), Some("Plus petites."));
    assert!(shown.problem.as_deref().is_some_and(|problem| problem.contains("pas partie")));
    assert_eq!(pill.count(), 1);
}

#[test]
fn the_queue_has_no_cap() {
    let mut pill = Pill::default();
    for _ in 0..30 {
        pill.enqueue(question(json!({ "question": "Q ?", "actions": ["Oui"] }), "c1")).unwrap();
    }
    assert_eq!(pill.queue.len(), 30);
}

#[test]
fn spoken_words_go_to_the_question_or_to_the_pill_conversation() {
    let mut pill = Pill::default();
    // Sans question : la conversation « Pastille », avec la consigne de la pastille.
    pill.start_listening();
    let effect = pill.route("Réponds à Paul que la livraison glisse à mardi");
    match effect {
        Effect::Send { conversation: None, text, question: None, contexts, .. } => {
            assert!(text.contains("mardi"));
            assert!(contexts[0]["text"].as_str().unwrap().contains("ask_user"));
            // Un contenu demandé s’ouvre au centre, une fenêtre chacun (AP-90).
            assert!(contexts[0]["text"].as_str().unwrap().contains("`together`"));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(pill.phase, Phase::Thinking);
    assert!(matches!(pill.route("   "), Effect::None));
    assert!(matches!(pill.phase, Phase::Reply { .. }));

    // Avec une question : « le premier » y répond, « montre-moi le 2 » ouvre le calque.
    let asked = tickets();
    pill.enqueue(asked.clone()).unwrap();
    assert!(matches!(pill.route("montre-moi le 2"), Effect::None));
    assert_eq!(pill.preview, Some((asked.id.clone(), "2".into())));
    assert_eq!(pill.windows(), (false, true), "la pop-up se cache derrière la grande vue (AP-162)");
    // « Envoie pas » n’est pas un accord : les mots vont à l’agent, rien ne part.
    let mut refusing = Pill::default();
    refusing.enqueue(asked.clone()).unwrap();
    refusing.route("montre-moi le 2");
    assert!(matches!(refusing.route("envoie pas"), Effect::Send { text, .. } if text.contains("envoie pas")));
    assert!(refusing.pending_undo.is_none());
    // « Envoie » pendant le calque : l’accord, annulable 5 s.
    assert_eq!(pill.route("envoie"), Effect::Delay { id: asked.id.clone() });
    assert!(pill.preview.is_none());
    assert!(matches!(&pill.phase, Phase::Confirmed { message: Some(m), undo: Some(_) } if m == "Envoyé à Paul"));
}

/// AP-156 : une réponse donnée au centre ferme la vue ; si elle ne part pas, la vue revient avec l’erreur, sans le
/// clavier. Arrivée chez l’agent, rien ne revient.
#[test]
fn a_reply_from_the_center_that_fails_brings_the_view_back() {
    let asked = tickets();
    let mut pill = Pill::default();
    pill.enqueue(asked.clone()).unwrap();
    pill.show(&asked.id, "2").unwrap();
    assert!(matches!(pill.answer(&asked.id, Answer::Words("Plus court".into())), Effect::Send { .. }));
    assert!(pill.preview.is_none(), "le geste se voit tout de suite");
    pill.release(&asked.id);
    assert_eq!(pill.preview, Some((asked.id.clone(), "2".into())));
    assert!(pill.quiet_preview && pill.question(&asked.id).unwrap().problem.is_some());
    pill.answer(&asked.id, Answer::Words("Plus court".into()));
    pill.delivered(&asked.id, false);
    pill.release(&asked.id);
    assert!(pill.preview.is_none());
}

/// AP-155 : le texte plié d’une carte s’ouvre au centre, même court ; jamais la grande fenêtre.
#[test]
fn a_short_news_opens_whole_at_the_center() {
    let mut pill = Pill::default();
    let report = Report::of("agent:mails", "Une réponse courte, que sa carte plie sur une quatrième ligne.");
    let id = report.stamp.id.clone();
    pill.told(report);
    pill.open_news(&id);
    let (shown, _) = pill.preview.clone().expect("la vue centrale");
    assert_eq!(pill.question(&shown).unwrap().conversation, "agent:mails");
}

/// AP-110 : le geste lu par Laya se fait, mais seulement devant l’écran qu’elle a lu, et jamais contre les mots exacts.
#[test]
fn a_gesture_read_by_laya_acts_only_on_the_screen_it_read() {
    use crate::ai::learned::gestes::Gesture;
    let asked = tickets();
    let agrees = |front: Option<&str>| Heard::of(Gesture::Agree, Act::Approve("2".into()), &asked.id, front);
    let opened = || {
        let mut pill = Pill::default();
        pill.enqueue(asked.clone()).unwrap();
        pill.route("montre-moi le 2");
        pill
    };
    assert_eq!(opened().route_heard("Nickel, balance", Some(&agrees(Some("2")))), Effect::Delay { id: asked.id.clone() });
    // Un autre contenu est passé devant pendant la lecture : les mots vont à l’agent.
    for other in [agrees(None), agrees(Some("1")), Heard::of(Gesture::Agree, Act::Approve("2".into()), "autre", Some("2"))] {
        let mut pill = opened();
        assert!(matches!(pill.route_heard("Nickel, balance", Some(&other)), Effect::Send { text, .. } if text.contains("Nickel")));
        assert!(pill.pending_undo.is_none());
    }
    // Les phrases exactes passent d’abord.
    let mut pill = opened();
    assert_eq!(pill.route_heard("ferme", Some(&agrees(Some("2")))), Effect::None);
    assert!(pill.pending_undo.is_none() && pill.preview.is_none());
    // Une carte d’autorisation ne se lit que mot pour mot.
    let mut pill = opened();
    pill.preview = None;
    pill.queue[0].approval = Some(crate::pill::question::Approval { id: "a".into(), detail: String::new(), options: Vec::new() });
    assert!(pill.screen().is_none());
}

/// « Attends », dit pendant le délai d’« Annuler », retient l’envoi ; une dictée en cours le fait patienter.
#[test]
fn words_during_the_undo_delay_hold_the_mail_back() {
    let mut pill = Pill::default();
    let asked = question(json!({ "question": "Je l’envoie ?", "items": [reply_ready("Envoyé à Paul")] }), "c1");
    let approved = |pill: &mut Pill| {
        pill.queue.retain(|_| false);
        pill.answering.clear();
        pill.enqueue(asked.clone()).unwrap();
        pill.phase = Phase::Closed;
        assert!(matches!(pill.approve(&asked.id, "1"), Effect::Delay { .. }));
    };
    for (said, refused) in [("Non, annule", false), ("annule", true), ("attends, change l’objet", false), ("euh non, pas encore", false), ("Wait, not yet", false), ("Nein, warte", false), ("no, espera", false), ("aspetta", false)] {
        approved(&mut pill);
        let effect = pill.route(said);
        assert!(pill.pending_undo.is_none(), "{said}");
        let Effect::Send { conversation, text, .. } = effect else { panic!("{said}") };
        assert_eq!(conversation.as_deref(), Some("c1"), "{said}");
        assert!(!text.contains("Accord") && (!refused || text.contains("refuse")), "{said} : {text}");
        assert!(matches!(pill.undo_expired(&asked.id), Effect::None), "{said} : rien ne part");
    }
    // Une autre demande ne retient rien.
    approved(&mut pill);
    assert!(matches!(pill.route("Quel temps fait-il demain ?"), Effect::Send { conversation: None, .. }));
    assert!(matches!(pill.undo_expired(&asked.id), Effect::Send { text, .. } if text.contains("Accord")));
    // Il parle encore, puis ses mots se transcrivent : l’envoi patiente.
    approved(&mut pill);
    pill.start_listening();
    assert_eq!(pill.undo_expired(&asked.id), Effect::Delay { id: asked.id.clone() });
    (pill.phase, pill.transcribing) = (Phase::Thinking, true);
    assert_eq!(pill.undo_expired(&asked.id), Effect::Delay { id: asked.id.clone() });
    let generation = pill.generation;
    assert!(matches!(pill.route_said("annule", None, generation).0, Effect::Send { text, .. } if text.contains("refuse")));
    assert!(matches!(pill.undo_expired(&asked.id), Effect::None));
}

fn letter() -> Value {
    json!({ "title": "Mail de Claire", "show": { "label": "Devis 2026-118", "caption": "Claire Fournier, 16:52", "body": "Bonjour," } })
}

fn reply_ready(done: &str) -> Value {
    json!({ "title": "Ta réponse", "show": { "label": "Re : Devis", "body": "C’est d’accord.", "action": { "label": "Envoyer", "done": done } } })
}

/// Un clic sur la carte : la question se lit en grand.
fn open_big(pill: &mut Pill, id: &str) {
    let front = pill.question(id).unwrap().front().unwrap();
    pill.show(id, &front).unwrap();
}

/// AP-90 : le mail et la réponse ont chacun leur fenêtre ; « envoie » vaut pour la réponse, la seule qui part.
#[test]
fn a_mail_and_its_reply_are_two_contents_and_send_means_the_reply() {
    let mut pill = Pill::default();
    let asked = question(json!({ "question": "Je l’envoie ?", "together": true, "items": [letter(), reply_ready("Envoyé à Claire")] }), "c1");
    pill.enqueue(asked.clone()).unwrap();
    open_big(&mut pill, &asked.id);
    assert_eq!(pill.preview, Some((asked.id.clone(), "2".into())), "la réponse devant, le mail à côté");
    assert_eq!(pill.windows(), (false, true), "la pop-up se cache derrière la grande vue (AP-162)");
    let view = serde_json::to_value(pill.view("")).unwrap();
    assert_eq!(view["question"]["together"], true);
    assert_eq!(view["question"]["items"][0]["show"]["caption"], "Claire Fournier, 16:52");
    assert_eq!(pill.route("envoie"), Effect::Delay { id: asked.id.clone() });
    assert!(matches!(&pill.pending_undo, Some((_, _, Answer::Approve(item))) if item == "2"));

    // Deux réponses prêtes côte à côte : Alfred ne devine pas laquelle part.
    let mut pill = Pill::default();
    let both = question(json!({ "question": "Je les envoie ?", "together": true, "items": [reply_ready("a"), reply_ready("b")] }), "c1");
    pill.enqueue(both.clone()).unwrap();
    open_big(&mut pill, &both.id);
    assert!(matches!(pill.route("envoie"), Effect::Send { text, .. } if text.contains("envoie")));
    assert!(pill.pending_undo.is_none());
}

/// AP-90 : « suivant », « montre-moi l’agenda », puis « ferme ». Rien n’était demandé : rien n’attend plus.
#[test]
fn contents_are_browsed_and_closed_by_voice() {
    let mut pill = Pill::default();
    let ticket = |title: &str| json!({ "title": title, "show": { "label": title, "body": "…" } });
    let asked = question(json!({ "question": "Tes tickets en retard.", "items": [ticket("PORT-214"), ticket("Agenda"), ticket("PORT-187")] }), "c1");
    pill.enqueue(asked.clone()).unwrap();
    open_big(&mut pill, &asked.id);
    let front = |pill: &Pill| pill.preview.clone().map(|(_, item)| item).unwrap_or_default();
    // Pas de boucle (AP-92) : au bout, on y reste, et Alfred le dit.
    let last = Phase::Reply { text: "C’était le dernier.".into(), reminder: None };
    let first = Phase::Reply { text: "C’était le premier.".into(), reminder: None };
    for (said, item, phase) in [
        ("Suivant", "2", Phase::Closed),
        ("le suivant", "3", Phase::Closed),
        ("suivant", "3", last),
        ("précédent", "2", Phase::Closed),
        ("montre-moi l’agenda", "2", Phase::Closed),
        ("Montre-moi le 1", "1", Phase::Closed),
        ("précédent", "1", first),
        ("la dernière", "3", Phase::Closed),
    ] {
        pill.start_listening();
        assert_eq!(pill.route(said), Effect::None, "{said}");
        assert_eq!((front(&pill).as_str(), pill.phase.clone()), (item, phase), "{said}");
    }
    // Échap pendant la dictée n’enlève que la dictée ; ensuite, les contenus.
    pill.start_listening();
    pill.step_back();
    assert_eq!(pill.windows(), (false, true));
    assert_eq!(pill.route("ferme"), Effect::None);
    pill.settle_stack();
    assert_eq!(pill.windows(), (false, false));
    assert!(pill.queue.is_empty(), "rien à demander : rien n’attend");

    // Un contenu que rien ne porte : l’agent va le chercher, l’écran se libère pendant ce temps.
    pill.enqueue(asked.clone()).unwrap();
    open_big(&mut pill, &asked.id);
    assert!(matches!(pill.route("montre-moi ma journée de demain"), Effect::Send { conversation: Some(c), .. } if c == "c1"));
    pill.settle_stack();
    assert_eq!(pill.windows(), (false, false));
}

/// « Voir en grand » sur une question en texte seul : la grande vue s’ouvre ; fermée, la question attend (AP-150).
#[test]
fn a_text_only_question_opens_large_and_stays() {
    let mut pill = Pill::default();
    let asked = question(json!({ "question": "Demain ou vendredi ?", "choices": ["Demain", "Vendredi"] }), "c1");
    pill.enqueue(asked.clone()).unwrap();
    pill.show(&asked.id, "").unwrap();
    assert_eq!((pill.windows().1, pill.shown().map(|shown| shown.id.clone())), (true, Some(asked.id.clone())));
    assert_eq!(pill.route("ferme"), Effect::None);
    assert!(pill.preview.is_none() && pill.queue.len() == 1);
}

/// Deux contenus montrés de suite par le même agent : le second attend dans sa carte, aucun ne se perd (AP-113).
#[test]
fn a_second_content_waits_for_the_first_to_close() {
    let mut pill = Pill::default();
    let shows = |title: &str| question(json!({ "question": title, "items": [{ "title": title, "show": { "label": title, "body": "…" } }] }), "c1");
    let (one, two) = (shows("Devis"), shows("Agenda"));
    pill.enqueue(one.clone()).unwrap();
    open_big(&mut pill, &one.id);
    pill.enqueue(two.clone()).unwrap();
    assert_eq!(pill.preview, Some((one.id.clone(), "1".into())));
    pill.close_preview();
    assert_eq!(pill.shown().map(|question| question.id.clone()), Some(two.id));
}

/// Un document seul se tourne page par page, aux mêmes mots qu’une suite ; un autre contenu repart à la première.
#[test]
fn a_document_alone_turns_its_pages() {
    let mut pill = Pill::default();
    let file = |name: &str| json!({ "title": name, "show": { "label": name, "file": format!("/tmp/{name}") } });
    let alone = question(json!({ "question": "Bilan", "items": [file("bilan.pptx")] }), "c1");
    pill.enqueue(alone.clone()).unwrap();
    open_big(&mut pill, &alone.id);
    let page = |pill: &Pill| pill.view("").preview.and_then(|preview| preview.page);
    assert_eq!(page(&pill), None, "pas encore ouvert");
    pill.paged("1", 100);
    for (said, at) in [("suivant", 2), ("va à la 42", 42), ("reviens", 41), ("la 200", 100), ("la dernière", 100), ("suivant", 100), ("au début", 1)] {
        pill.route(said);
        assert_eq!(page(&pill), Some(at), "{said}");
    }
    // Rouvert, relu : la fenêtre redit ses pages, la place reste.
    pill.browse(&questions::Browse::Page(7));
    pill.paged("1", 100);
    assert_eq!(page(&pill), Some(7));
    pill.show(&alone.id, "1").unwrap();
    pill.paged("1", 100);
    assert_eq!(page(&pill), Some(1));

    // Dans une suite, « suivant » passe au fichier d’après.
    let mut pill = Pill::default();
    let several = question(json!({ "question": "Documents", "items": [file("a.pdf"), file("b.docx")] }), "c1");
    pill.enqueue(several.clone()).unwrap();
    open_big(&mut pill, &several.id);
    pill.paged("1", 12);
    pill.route("suivant");
    assert_eq!((page(&pill), pill.preview.clone().map(|(_, item)| item)), (None, Some("2".into())));
}

/// Une réponse attendue ne se perd pas en fermant ; des boutons ou un élément sans contenu gardent la carte.
#[test]
fn closing_contents_keeps_a_question_that_waits() {
    let mut pill = Pill::default();
    let asked = question(json!({ "question": "Laquelle je garde ?", "items": [letter(), letter()] }), "c1");
    pill.enqueue(asked.clone()).unwrap();
    open_big(&mut pill, &asked.id);
    assert!(!matches!(questions::interpret_browse("c’est bon", &asked, 1), Some(questions::SpokenPreview::Close)), "« c’est bon » peut être un accord");
    pill.close_preview();
    assert_eq!(pill.shown().map(|question| question.id.clone()), Some(asked.id.clone()));
    let mut pill = Pill::default();
    pill.enqueue(tickets()).unwrap();
    assert!(pill.preview.is_none(), "la carte montre les boutons");
}

#[test]
fn an_undoable_action_waits_five_seconds_and_can_be_taken_back() {
    let mut pill = Pill::default();
    let asked = tickets();
    pill.enqueue(asked.clone()).unwrap();
    pill.show(&asked.id, "2").unwrap();
    assert!(pill.show(&asked.id, "1").is_err(), "le premier n’a rien à montrer");
    assert_eq!(pill.approve(&asked.id, "2"), Effect::Delay { id: asked.id.clone() });
    let Phase::Confirmed { undo: Some(undo), .. } = &pill.phase else { panic!() };
    assert!(undo.expires_at - now_ms() > UNDO_MS - 1000);
    // « Annuler » : l’agent apprend le refus, rien n’est envoyé.
    match pill.undo(&asked.id) {
        Effect::Send { text, .. } => assert!(text.contains("refuse"), "{text}"),
        other => panic!("{other:?}"),
    }
    assert!(matches!(pill.undo_expired(&asked.id), Effect::None), "le délai ne fait plus rien");

    // Sans « Annuler », le délai passé fait partir l’accord.
    let mut pill = Pill::default();
    pill.enqueue(asked.clone()).unwrap();
    pill.preview = Some((asked.id.clone(), "2".into()));
    pill.approve(&asked.id, "2");
    match pill.undo_expired(&asked.id) {
        Effect::Send { text, .. } => assert!(text.contains("Accord : « Envoyer »"), "{text}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(pill.phase, Phase::Closed, "après l’action, tout se ferme");
}

#[test]
fn an_irreversible_action_leaves_at_the_explicit_agreement_only() {
    let mut pill = Pill::default();
    let asked = question(
        json!({ "question": "Je publie ?", "items": [{ "title": "Annonce", "show": { "label": "Annonce", "body": "Texte", "action": { "label": "Publier", "irreversible": true } } }] }),
        "c1",
    );
    pill.enqueue(asked.clone()).unwrap();
    pill.show(&asked.id, "1").unwrap();
    // Un « oui » vague n’est pas l’accord d’une action irréversible : l’agent l’interprète.
    match pill.route("ça a l’air bien") {
        Effect::Send { text, .. } => assert!(text.contains("ça a l’air bien")),
        other => panic!("{other:?}"),
    }
    let mut pill = Pill::default();
    pill.enqueue(asked.clone()).unwrap();
    pill.show(&asked.id, "1").unwrap();
    match pill.route("Publier") {
        Effect::Send { text, .. } => assert!(text.contains("Accord : « Publier »")),
        other => panic!("{other:?}"),
    }
    assert!(pill.pending_undo.is_none(), "pas d’« Annuler » pour une action irréversible");
}

/// « C’est confié à Mails » ne se montre pas ; la réponse d’un autre tour, pendant que Mails travaille, se montre.
#[test]
fn entrusting_work_is_never_a_reply() {
    let fil = "fil-confie";
    let before = now_ms();
    assert!(!crate::pill::activities::live_view::only_entrusts(fil, before, "Il est 18 h."), "rien n’est confié");
    activities::entrusted(fil);
    assert!(crate::pill::activities::live_view::only_entrusts(fil, before, "C’est délégué à l’agent Mails."));
    assert_eq!(spoken(fil, before, "", None, true, false), None, "rien à dire non plus");
    assert!(!crate::pill::activities::live_view::only_entrusts(fil, before, "Lesquels, ceux de Paul ?"), "une question se montre");
    assert!(!crate::pill::activities::live_view::only_entrusts(fil, before, "Paul a répondu.\n\nMails lit le reste."), "un contenu se montre");
    assert!(!crate::pill::activities::live_view::only_entrusts(fil, now_ms() + 1, "Il est 18 h."), "le tour suivant répond");
    let mut pill = Pill::default();
    pill.start_listening();
    pill.route("Lis mes mails.");
    pill.replied(pill.generation, fil, "", before, None);
    assert_eq!(pill.phase, Phase::Closed, "l’avatar de Mails tourne, la barre attend");
}

#[test]
fn the_reply_shows_short_and_whole_in_a_card_when_long() {
    let mut pill = Pill::default();
    pill.start_listening();
    pill.route("Quelle heure est-il à Tokyo ?");
    let generation = pill.generation;
    pill.replied(generation, "pastille-1", "Il est 18 h 42 à Tokyo.", now_ms(), None);
    assert_eq!(pill.phase, Phase::Reply { text: "Il est 18 h 42 à Tokyo.".into(), reminder: None });
    pill.replied(generation, "pastille-1", &"mot ".repeat(60), now_ms(), None);
    // Longue, elle passe dans la barre, sous la demande ; un clic l’ouvre en grand. Aucune carte (AP-145).
    let Phase::Report { report: front } = pill.phase.clone() else { panic!("{:?}", pill.phase) };
    assert!(!pill.stack.open && front.content.is_some());
    assert_eq!((front.conversation.as_str(), front.text.as_str()), ("pastille-1", "mot ".repeat(60).trim()));
    assert_eq!(front.title.as_deref(), Some("Quelle heure est-il à Tokyo ?"));
    assert_eq!(pill.count(), 0, "une information ne compte pas");
    // Le plan ne se montre que pendant la réflexion.
    assert_eq!(pill.view("").asked.as_deref(), Some("Quelle heure est-il à Tokyo ?"));
    pill.plan = Some("1/2 · Chercher".into());
    assert_eq!(pill.view("").plan, None);
    pill.phase = Phase::Thinking;
    assert_eq!(pill.view("").plan, None, "Laya lit, ou un autre agent l’a : ce n’est pas son plan (AP-120)");
    assert!(pill.takes(generation));
    assert_eq!(pill.view("").plan.as_deref(), Some("1/2 · Chercher"));
    // Une réponse d’une demande plus ancienne ne remplace rien ; fermée par Échap, la pastille ne se rouvre pas.
    pill.start_listening();
    pill.replied(generation, "pastille-1", "Vieux", now_ms(), None);
    assert_eq!(pill.phase, Phase::Listening);
    let current = pill.generation;
    pill.dismiss();
    pill.replied(current, "pastille-1", "Réponse", now_ms(), None);
    assert_eq!(pill.phase, Phase::Closed);
    // Rien n’est perdu : libre, la pastille montre d’elle-même la dernière réponse, jusqu’à « Fermer ».
    pill.next_report();
    assert_eq!(pill.phase, Phase::Report { report: Report { said: true, ..plain("pastille-1", "Réponse") } });
    pill.report("c2", "La page **Builds** est prête.\n\n- liste\n- détail", false);
    pill.next_report();
    assert!(matches!(&pill.phase, Phase::Report { report } if report.text == "Réponse"), "un compte rendu à la fois");
    pill.dismiss();
    pill.next_report();
    assert!(matches!(&pill.phase, Phase::Report { report } if report.conversation == "c2" && report.text == "La page **Builds** est prête.\n\n- liste\n- détail" && report.content.is_some()));
    assert_eq!(shown_text(&"é".repeat(MAX_SHOWN)).chars().count(), MAX_SHOWN);
    assert!(shown_text(&"é".repeat(MAX_SHOWN + 1)).ends_with("é…"));
    // Une question posée pendant le tour parle pour lui.
    let mut pill = Pill::default();
    pill.start_listening();
    pill.route("Trie mes tickets");
    let started = now_ms() - 10;
    pill.enqueue(question(json!({ "question": "Lequel d’abord ?", "choices": ["A", "B"] }), "pastille-1")).unwrap();
    pill.replied(pill.generation, "pastille-1", "Je vous pose la question.", started, None);
    assert_eq!(pill.phase, Phase::Closed);
    assert!(pill.shown().is_some());
}

#[test]
fn a_mirrored_approval_is_answered_with_its_options() {
    let mut pill = Pill::default();
    let mut asked = question(json!({ "question": "Écrire avec jira/creer", "actions": ["x"] }), "c1");
    asked.actions.clear();
    asked.approval = Some(crate::pill::question::Approval {
        id: "alfred-1".into(),
        detail: "Entrée".into(),
        options: vec![
            crate::pill::question::ApprovalOption { id: "once".into(), kind: "allow".into() },
            crate::pill::question::ApprovalOption { id: "deny".into(), kind: "deny".into() },
        ],
    });
    pill.enqueue(asked.clone()).unwrap();
    assert!(pill.persisted().is_empty(), "un double de carte d’accord n’est pas gardé");
    // Une réserve n’autorise rien : la carte reste.
    for said in ["oui mais attends", "autorise pas", "ok non"] {
        assert_eq!(pill.route(said), Effect::None, "{said}");
        assert_eq!(pill.queue.len(), 1, "{said}");
    }
    assert_eq!(pill.route("Autorise"), Effect::Approval { id: "alfred-1".into(), option: "once".into() });
    assert!(pill.queue.is_empty());
    pill.enqueue(asked.clone()).unwrap();
    assert!(pill.forget_approval("alfred-1"));
    assert!(pill.queue.is_empty());
}

/// La demande vient de la pastille : la carte d’accord s’y montre pendant qu’Alfred réfléchit, même si sa fenêtre
/// est devant, et l’accord (au clic) la laisse attendre la réponse.
#[test]
fn an_approval_shows_in_the_pill_while_the_agent_works_on_its_request() {
    let mut pill = Pill::default();
    assert!(pill.mirrors("alfred-1", false) && !pill.mirrors("alfred-1", true));
    let Effect::Send { .. } = pill.route("résume la réunion d’hier") else { panic!("la demande part") };
    assert!(pill.mirrors("alfred-1", true));
    let mut asked = question(json!({ "question": "Je lance l’écoute de la réunion ?", "actions": ["x"] }), "c1");
    asked.actions.clear();
    asked.approval = Some(crate::pill::question::Approval {
        id: "alfred-1".into(),
        detail: "Micro".into(),
        options: vec![
            crate::pill::question::ApprovalOption { id: "once".into(), kind: "allow".into() },
            crate::pill::question::ApprovalOption { id: "deny".into(), kind: "deny".into() },
        ],
    });
    pill.enqueue(asked.clone()).unwrap();
    assert!(!pill.mirrors("alfred-1", false), "pas de second double");
    assert_eq!(pill.phase, Phase::Thinking);
    assert_eq!(pill.shown().map(|shown| shown.id.clone()), Some(asked.id.clone()));
    assert_eq!(pill.windows(), (true, false));
    // Au clic : l’accord part, la réponse d’Alfred est encore attendue.
    let generation = pill.generation;
    let clicked = pill.answer(&asked.id, Answer::Action { id: "once".into(), item: None });
    assert_eq!(clicked, Effect::Approval { id: "alfred-1".into(), option: "once".into() });
    assert_eq!(pill.phase, Phase::Thinking);
    pill.replied(generation, "c1", "J’écoute la réunion.", 0, None);
    assert_eq!(pill.phase, Phase::Reply { text: "J’écoute la réunion.".into(), reminder: None });
    // À la voix : la dictée répond à la carte.
    for (said, option) in [("D’accord", "once"), ("Oui, vas-y.", "once"), ("Non", "deny")] {
        pill.route("écoute la réunion");
        pill.enqueue(asked.clone()).unwrap();
        pill.start_listening();
        assert_eq!(pill.route(said), Effect::Approval { id: "alfred-1".into(), option: option.into() }, "{said}");
    }
}

#[test]
fn a_change_typed_after_show_me_goes_to_the_agent() {
    let mut pill = Pill::default();
    let asked = tickets();
    pill.enqueue(asked.clone()).unwrap();
    pill.show(&asked.id, "2").unwrap();
    assert_eq!(pill.route("modifie"), Effect::None);
    assert_eq!(pill.phase, Phase::Typing { change: Some((asked.id.clone(), "2".into())) });
    match pill.route("Mets mardi 24 au lieu de mardi 23") {
        Effect::Send { text, question: Some(q), .. } => {
            assert_eq!(q, asked.id);
            assert!(text.contains("modifier l’élément 2") && text.contains("mardi 24"), "{text}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_spoken_request_asks_for_the_phrase_to_say_and_a_question_is_said() {
    // AP-11 : une demande dite part avec la consigne « Demande vocale » ; la réponse de cette demande sera dite.
    let mut pill = Pill::default();
    pill.start_listening();
    let mut effect = pill.route("Quelle heure est-il à Tokyo ?");
    if let Effect::Send { contexts, .. } = &effect {
        assert!(!voiced(contexts), "une demande tapée ne se dit pas");
    }
    voice_request(&mut effect);
    let Effect::Send { contexts, .. } = &effect else { panic!("{effect:?}") };
    // La consigne part avec la demande : une autre demande, ou « Fermer », ne la rend pas muette.
    assert!(voiced(contexts));
    // Une question posée par la conversation pendant la demande : la voix dit la question, pas le contenu montré.
    let mut asked = question(
        json!({ "question": "J’ai préparé une réponse à Paul. Je l’envoie ?", "items": [{ "title": "Réponse à Paul", "show": { "label": "Mail", "body": "Bonjour Paul, c’est noté pour jeudi. Cordialement." } }] }),
        "pastille-1",
    );
    asked.asked_at = 2_000;
    pill.enqueue(asked).unwrap();
    assert_eq!(pill.asked_since("pastille-1", 1_000).map(|asked| asked.question.as_str()), Some("J’ai préparé une réponse à Paul. Je l’envoie ?"));
    assert_eq!(pill.asked_since("pastille-1", 3_000), None, "une question d’avant la demande ne parle pas pour elle");
    assert_eq!(pill.asked_since("autre", 0), None);
}
