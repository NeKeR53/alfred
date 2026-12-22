//! Capacités d’Alfred pour les agents (AP-14) : chaque outil appelle le service du cœur déjà appelé par le SDK, un
//! agent à fiche n’a que ses capacités cochées, l’écoute suit la case « Réunions », et l’activité
//! « J’écoute la réunion » vit tant que l’écoute tourne.

use super::*;
use crate::agent_roster::{bind, save_by_user};
use crate::clients::testing::test_state;

/// Appels faits à l’enregistreur remplacé : commande et arguments.
static CALLS: Mutex<Vec<(String, Value)>> = Mutex::new(Vec::new());

/// L’enregistreur des réunions sans micro ni son du système : il fait ce que fait le vrai à l’ouverture et à la
/// fermeture (`meetings/mod.rs` : `meeting_started`, `meeting_ended` de la pastille), sans rien enregistrer.
pub(super) fn fake_core(state: &Shared, command: &str, args: &Value) -> Option<AppResult<Value>> {
    match command {
        "meetings.record.start" => {
            let title = args["title"].as_str().unwrap_or("Réunion").to_string();
            let id = format!("essai-{}", title.to_lowercase().replace(' ', "-"));
            if title == "Sans micro" {
                let cause = "Enregistrement impossible : aucun micro.";
                return Some(Err(AppError::new(cause)));
            }
            CALLS.lock().unwrap().push((command.to_string(), args.clone()));
            crate::pill::activities::meeting_started(state, &id, &title);
            Some(Ok(json!({ "id": id, "title": title, "status": "recording", "segments": [] })))
        }
        "meetings.record.stop" => {
            let id = CALLS
                .lock()
                .unwrap()
                .iter()
                .rev()
                .find(|(called, _)| called == "meetings.record.start")
                .map(|(_, args)| format!("essai-{}", args["title"].as_str().unwrap_or("Réunion").to_lowercase().replace(' ', "-")))
                .unwrap_or_default();
            crate::pill::activities::meeting_ended(state, &id);
            Some(Ok(json!({ "id": id, "status": "transcribing" })))
        }
        _ => None,
    }
}

fn started(title: &str) -> usize {
    CALLS.lock().unwrap().iter().filter(|(called, args)| called == "meetings.record.start" && args["title"] == title).count()
}

fn answer(conversation: &'static str, value: Option<&'static str>) {
    let mut answers = crate::code_mode::TEST_ANSWERS.lock().unwrap();
    answers.retain(|(asked, _)| *asked != conversation);
    if let Some(value) = value {
        answers.push((conversation, value));
    }
}

/// L’activité de la réunion `title`, telle que la pastille la reçoit.
async fn listening(state: &Shared, title: &str) -> Option<Value> {
    let view = crate::dispatch::dispatch(state.clone(), "pill.activities.state", json!({})).await.unwrap();
    view["activities"].as_array()?.iter().find(|activity| activity["detail"] == title).cloned()
}

async fn run(state: &Shared, conversation: &str, name: &str, args: Value) -> AppResult<Value> {
    crate::agent_tools::run_tool(state, conversation, name, &args).await
}

/// Conversations d’un agent en « Accord à chaque action » : il demande l’accord.
fn asking(state: &Shared, conversations: &[&'static str]) {
    save_by_user(state, &json!({ "name": "Greffier", "mission": "Prend les notes.", "capabilities": ["meetings"] })).unwrap();
    for conversation in conversations {
        bind(state, conversation, "greffier").unwrap();
        crate::consents::TEST_AUTONOMY.lock().unwrap().push((conversation, crate::agents::session::Autonomy::Strict));
    }
}

/// Alfred : la demande de l’utilisateur vaut accord. Aucune carte, même si elle serait refusée.
#[tokio::test(flavor = "multi_thread")]
async fn alfred_starts_listening_without_a_card() {
    let (state, _dir) = test_state();
    answer("ecoute-alfred", Some("deny"));
    let reply = run(&state, "ecoute-alfred", "meeting_start", json!({ "title": "Point direct" })).await.unwrap();
    assert_eq!(reply["meeting"]["id"], "essai-point-direct", "{reply}");
    // Sans cette consigne, l’agent relisait la transcription en boucle et la pastille restait sur « réfléchit ».
    let next = reply["next"].as_str().unwrap();
    assert!(next.contains("termine ton tour") && next.contains("Ne la lis pas en boucle"), "{next}");
    assert_eq!(started("Point direct"), 1);
    assert!(listening(&state, "Point direct").await.is_some(), "la pastille montre l’écoute");
    run(&state, "ecoute-alfred", "meeting_stop", json!({})).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn strict_listening_waits_for_the_consent_once_per_conversation_and_its_activity_lives_while_it_runs() {
    let (state, _dir) = test_state();
    asking(&state, &["ecoute-1", "ecoute-2"]);
    let start = |conversation: &'static str| {
        let state = state.clone();
        async move { run(&state, conversation, "meeting_start", json!({ "title": "Point budget" })).await }
    };
    // Sans réponse, puis refusée : rien ne s’enregistre.
    answer("ecoute-1", None);
    assert!(start("ecoute-1").await.unwrap_err().message.contains("Pas de réponse"));
    answer("ecoute-1", Some("deny"));
    assert!(start("ecoute-1").await.unwrap_err().message.contains("refusé"));
    assert_eq!(started("Point budget"), 0, "aucun enregistrement sans accord");

    // Acceptée : l’enregistreur du cœur démarre, la pastille montre l’écoute et « Ouvrir » mène à la conversation.
    answer("ecoute-1", Some("once"));
    let reply = start("ecoute-1").await.unwrap();
    assert_eq!(reply["meeting"]["id"], "essai-point-budget", "{reply}");
    assert!(reply["meeting"].get("segments").is_none(), "l’agent ne reçoit pas les passages bruts");
    assert_eq!(started("Point budget"), 1);
    let activity = listening(&state, "Point budget").await.expect("activité « J’écoute la réunion »");
    assert_eq!(activity["kind"], "listening");
    assert_eq!(activity["open"], json!({ "kind": "conversation", "target": "ecoute-1" }));

    // Arrêtée : l’activité se ferme avec l’enregistrement.
    run(&state, "ecoute-1", "meeting_stop", json!({})).await.unwrap();
    assert!(listening(&state, "Point budget").await.is_none(), "pas d’activité fantôme");

    // Dans la même conversation, plus de carte ; dans une autre, la carte revient.
    answer("ecoute-1", None);
    start("ecoute-1").await.unwrap();
    assert_eq!(started("Point budget"), 2);
    run(&state, "ecoute-1", "meeting_stop", json!({})).await.unwrap();
    answer("ecoute-2", None);
    assert!(start("ecoute-2").await.unwrap_err().message.contains("Pas de réponse"));
    assert_eq!(started("Point budget"), 2);
}

/// L’accord tarde : la commande rend la main avant les 10 s de Codex, une commande relancée rejoint la même carte, et
/// l’écoute démarre seule à l’accord. Avant, la commande coupée emportait la demande et « Autoriser » ne faisait rien.
#[tokio::test(flavor = "multi_thread")]
async fn a_late_consent_still_starts_the_recording_after_the_command_has_returned() {
    let (state, _dir) = test_state();
    asking(&state, &["ecoute-lente"]);
    let start = || run(&state, "ecoute-lente", "meeting_start", json!({ "title": "Point lent" }));
    answer("ecoute-lente", Some(crate::agents::session::TEST_WAITS));
    let asked = std::time::Instant::now();
    for _ in 0..2 {
        assert_eq!(start().await.unwrap()["status"], "waiting_for_consent");
    }
    assert!(asked.elapsed() < Duration::from_secs(5));
    assert_eq!(started("Point lent"), 0, "rien ne s’enregistre avant l’accord");

    crate::agents::session::answer_own("alfred-essai-ecoute-lente", "once");
    for _ in 0..100 {
        if listening(&state, "Point lent").await.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(started("Point lent"), 1, "une seule écoute pour deux commandes");
    let activity = listening(&state, "Point lent").await.expect("activité « J’écoute la réunion »");
    assert_eq!(activity["open"], json!({ "kind": "conversation", "target": "ecoute-lente" }));
    run(&state, "ecoute-lente", "meeting_stop", json!({})).await.unwrap();
}

/// Une commande tuée par le harnais n’emporte ni la demande, ni sa suite ; une panne tardive prévient l’utilisateur,
/// un refus non : il vient de le dire.
#[tokio::test(flavor = "multi_thread")]
async fn a_failure_after_the_command_is_gone_reaches_the_user() {
    let (state, _dir) = test_state();
    asking(&state, &["ecoute-refusee", "ecoute-panne"]);
    let mut events = state.events.subscribe();
    let ask = |conversation: &'static str, title: &'static str, choice: &'static str| {
        let state = state.clone();
        async move {
            answer(conversation, Some(crate::agents::session::TEST_WAITS));
            let args = json!({ "title": title });
            let killed = tokio::time::timeout(Duration::from_millis(100), run(&state, conversation, "meeting_start", args)).await;
            assert!(killed.is_err(), "la commande est coupée pendant l’attente");
            crate::agents::session::answer_own(&format!("alfred-essai-{conversation}"), choice);
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    };
    ask("ecoute-refusee", "Point refusé", "deny").await;
    assert_eq!(started("Point refusé"), 0);
    ask("ecoute-panne", "Sans micro", "once").await;
    let mut told = Vec::new();
    while let Ok(event) = events.try_recv() {
        if event.name == "agent:notify" {
            told.push(event.payload);
        }
    }
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["conversation"], "ecoute-panne");
    assert!(told[0]["body"].as_str().unwrap().contains("aucun micro"), "{told:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_card_agent_only_has_its_checked_capabilities_and_alfred_has_all() {
    let (state, _dir) = test_state();
    let names = |conversation: &str| -> Vec<String> {
        crate::agent_tools::tools(&state, conversation).iter().filter_map(|tool| tool["name"].as_str().map(str::to_string)).collect()
    };
    // Alfred : toutes les capacités.
    // Le travail lui-même se confie (AP-45) : c’est son worker qui en a les outils.
    crate::agents::delegation::test_entrust(&state, "alfred-1", "worker-1");
    let alfred = [names("alfred-1"), names("worker-1")].concat();
    for tool in TOOL_NAMES.iter().chain(&["db_query", "look_at_image", "memory_search"]) {
        assert!(alfred.iter().any(|name| name == tool), "Alfred n’a pas {tool}");
    }

    // Une fiche avec les seuls documents : ni réunions ni base, mais la mémoire (commune à tous).
    save_by_user(&state, &json!({ "name": "Lecteur", "mission": "Lit les contrats.", "capabilities": ["documents"] })).unwrap();
    let card = |id: &str| crate::agent_roster::find(&state, id).unwrap().unwrap().definition;
    assert_eq!(card("lecteur").capabilities, Some(vec!["documents".to_string()]));
    bind(&state, "lecteur-1", "lecteur").unwrap();
    let reader = names("lecteur-1");
    assert!(reader.iter().any(|name| name == "read_document"));
    assert!(reader.iter().any(|name| name == "document_pages"), "montrer les pages fait partie des documents");
    assert!(reader.iter().any(|name| name == "memory_search"));
    for refused in ["meeting_start", "db_query", "search", "notify", "job_start"] {
        assert!(!reader.iter().any(|name| name == refused), "{refused} montré hors fiche");
    }
    let refused = run(&state, "lecteur-1", "meeting_start", json!({})).await.unwrap_err().message;
    assert!(refused.contains("case « Réunions »") && refused.contains("Accès à Alfred"), "{refused}");
    let refused = run(&state, "lecteur-1", "db_query", json!({ "sql": "SELECT 1" })).await.unwrap_err().message;
    assert!(refused.contains("capacité"), "{refused}");
    // Lancer un script est à tous (AP-97) ; les modules restent à la case « Services en ligne ».
    let cli = crate::agent_cli::handle(&state, "lecteur-1", &json!({ "argv": ["api"] })).await.unwrap_err().message;
    assert!(cli.contains("Services en ligne"), "`alfred api` hors fiche : {cli}");

    // Une fiche d’avant AP-14 (sans liste) garde ce qu’elle avait : les capacités `default`, pas les nouvelles.
    save_by_user(&state, &json!({ "name": "Ancien", "mission": "Suit les relances." })).unwrap();
    assert_eq!(card("ancien").capabilities, None);
    assert!(granted(&card("ancien")).contains(&"db".to_string()));
    let file = state.space().unwrap().root.join("agents/ancien/agent.json");
    assert!(!std::fs::read_to_string(file).unwrap().contains("capabilities"), "l’empreinte d’une fiche ancienne ne change pas");
    bind(&state, "ancien-1", "ancien").unwrap();
    let previous = names("ancien-1");
    assert!(previous.iter().any(|name| name == "db_query") && previous.iter().any(|name| name == "say"));
    assert!(!previous.iter().any(|name| name == "meeting_start"));

    // Une capacité inconnue est refusée.
    assert!(save_by_user(&state, &json!({ "name": "X", "mission": "x", "capabilities": ["llm"] })).is_err());

    // Case « Réunions » cochée (AP-95) : l’écoute part sans carte, même si elle serait refusée, dans le fil et chez un
    // délégué de l’agent. Le délégué d’un agent sans la case est refusé, avec le nom de la case.
    save_by_user(&state, &json!({ "name": "Scribe", "mission": "Prend les notes.", "capabilities": ["meetings"] })).unwrap();
    bind(&state, "scribe-1", "scribe").unwrap();
    for (agent, thread, child) in [("scribe", "scribe-1", "aide-scribe"), ("lecteur", "lecteur-1", "aide-lecteur")] {
        crate::agents::delegation::test_entrust(&state, thread, child);
        crate::agent_roster::bind_delegate(&state, child, agent).unwrap();
    }
    for (count, conversation) in ["scribe-1", "aide-scribe"].into_iter().enumerate() {
        answer(conversation, Some("deny"));
        run(&state, conversation, "meeting_start", json!({ "title": "Comite scribe" })).await.unwrap();
        assert_eq!(started("Comite scribe"), count + 1, "{conversation}");
        assert!(listening(&state, "Comite scribe").await.is_some(), "la pastille montre l’écoute");
        run(&state, conversation, "meeting_stop", json!({})).await.unwrap();
    }
    let refused = run(&state, "aide-lecteur", "meeting_start", json!({ "title": "Comite scribe" })).await.unwrap_err().message;
    assert!(refused.contains("case « Réunions »"), "{refused}");
    assert_eq!(started("Comite scribe"), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn each_tool_calls_the_service_the_sdk_already_uses() {
    use crate::space::{FunctionDecl, IndexDecl, ModuleManifest};
    let (state, dir) = test_state();
    let space = state.space().unwrap();
    crate::agents::delegation::test_entrust(&state, "alfred-1", "outils");

    // Documents : la lecture des documents des modules (`documents::extract_text`), par un chemin.
    let docx = dir.path().join("Contrat.docx");
    let blocks: Vec<crate::documents::Block> = serde_json::from_value(json!([{ "type": "paragraph", "text": "Préavis de trois mois." }])).unwrap();
    std::fs::write(&docx, crate::office::render_docx(Some("Contrat"), &blocks).unwrap()).unwrap();
    let read = run(&state, "outils", "read_document", json!({ "path": docx.to_string_lossy() })).await.unwrap();
    assert!(read["text"].as_str().unwrap().contains("Préavis de trois mois."), "{read}");
    assert!(run(&state, "outils", "read_document", json!({ "path": "relatif.pdf" })).await.unwrap_err().message.contains("absolu"));
    // Pages en images (AP-92) : le rendu de hayro, déjà celui de l’OCR, à montrer en présentation.
    let pdf = dir.path().join("Revue.pdf");
    let pages: Vec<crate::documents::Block> =
        serde_json::from_value(json!([{ "type": "heading", "text": "Un" }, { "type": "pageBreak" }, { "type": "heading", "text": "Deux" }])).unwrap();
    std::fs::write(&pdf, crate::documents::render_pdf(None, &pages)).unwrap();
    let shown = run(&state, "outils", "document_pages", json!({ "path": pdf.to_string_lossy() })).await.unwrap();
    assert_eq!(shown["total"], 2, "{shown}");
    assert!(Path::new(shown["pages"][1]["image"].as_str().unwrap()).is_file(), "{shown}");
    assert!(shown["show"].as_str().unwrap().contains("show.image"), "{shown}");
    let later = run(&state, "outils", "document_pages", json!({ "path": pdf.to_string_lossy(), "from": 2 })).await.unwrap();
    assert_eq!(later["pages"][0]["page"], 2, "{later}");
    assert!(run(&state, "outils", "document_pages", json!({ "path": "relatif.pdf" })).await.unwrap_err().message.contains("absolu"));

    // Recherche : l’index plein texte d’un module (`module_search::query`), tous modules confondus.
    let manifest = ModuleManifest {
        id: "notes".into(),
        name: "Notes".into(),
        search: vec![IndexDecl { id: "texte".into(), table: "notes_n".into(), key: "uid".into(), columns: vec!["corps".into()], files: vec![] }],
        functions: vec![
            FunctionDecl { id: "importer".into(), effect: Some(crate::space::Effect::Write), ..Default::default() },
            FunctionDecl { id: "compter".into(), effect: Some(crate::space::Effect::Read), ..Default::default() },
        ],
        ..Default::default()
    };
    space.write_module(&manifest).unwrap();
    std::fs::create_dir_all(space.module_dir("notes").join("migrations")).unwrap();
    std::fs::write(space.module_dir("notes").join("migrations/0001.sql"), "CREATE TABLE notes_n (uid TEXT PRIMARY KEY, corps TEXT);").unwrap();
    crate::space_db::apply_migrations(&space).unwrap();
    let values = [rusqlite::types::Value::Text("a".into()), rusqlite::types::Value::Text("Réunion budget de l’été".into())];
    crate::space_db::run(&space, "notes", "INSERT INTO notes_n (uid, corps) VALUES (?1, ?2)", &values, true).unwrap();
    let found = run(&state, "outils", "search", json!({ "text": "budget ete" })).await.unwrap();
    assert_eq!(found["results"][0]["module"], "notes", "{found}");
    assert_eq!(found["results"][0]["key"], "a");
    assert!(run(&state, "outils", "semantic_search", json!({ "text": "x" })).await.is_err(), "aucun index sémantique : dit");

    // Réunions : la liste et l’import du cœur (`meetings.list`, `meetings.import`).
    let listed = run(&state, "outils", "meetings", json!({})).await.unwrap();
    assert_eq!(listed, json!({ "meetings": [], "recording": null }));
    let missing = run(&state, "outils", "transcribe_audio", json!({ "path": "/nulle/part.m4a" })).await.unwrap_err().message;
    assert!(missing.contains("introuvable"), "{missing}");
    assert!(run(&state, "outils", "meeting_read", json!({})).await.unwrap_err().message.contains("Aucune réunion"));

    // Tâches de fond (`frame.jobs.start`) : une lecture part ; en « Accord à chaque action », une écriture attend
    // la carte. Les autres modes : `code_mode::tests`.
    crate::consents::TEST_AUTONOMY.lock().unwrap().push(("outils", crate::agents::session::Autonomy::Strict));
    answer("outils", Some("deny"));
    let refused = run(&state, "outils", "job_start", json!({ "function": "notes/importer" })).await.unwrap_err().message;
    assert!(refused.contains("refusé"), "{refused}");
    answer("outils", None);
    crate::consents::TEST_AUTONOMY.lock().unwrap().retain(|(conversation, _)| *conversation != "outils");
    let job = run(&state, "outils", "job_start", json!({ "function": "notes/compter", "title": "Compte" })).await.unwrap();
    let id = job["job"]["id"].as_str().unwrap().to_string();
    let listed = run(&state, "outils", "jobs", json!({})).await.unwrap();
    assert!(listed.as_array().unwrap().iter().any(|job| job["id"] == id && job["module"] == "notes"), "{listed}");
    assert_eq!(run(&state, "outils", "jobs", json!({ "id": id })).await.unwrap()["title"], "Compte");
    run(&state, "outils", "job_cancel", json!({ "id": id })).await.unwrap();

    // Notification : la coquille la montre (`agent:notify`, comme `shell.notify`) et dit si le système l’a reçue.
    let mut events = state.events.subscribe();
    let shell = state.clone();
    tokio::spawn(async move {
        while let Ok(event) = events.recv().await {
            if event.name == "agent:notify" {
                assert_eq!(event.payload["title"], "Import fini");
                assert_eq!(event.payload["source"], "Alfred");
                let request = event.payload["requestId"].as_str().unwrap().to_string();
                shell.resolve_ui(&request, Ok(json!({ "system": true }))).unwrap();
                break;
            }
        }
    });
    let notified = run(&state, "outils", "notify", json!({ "title": "Import fini", "tone": "success" })).await.unwrap();
    assert_eq!(notified, json!({ "shown": true, "system": true }));
    assert!(run(&state, "outils", "notify", json!({ "title": "x", "tone": "rouge" })).await.is_err());
}

#[test]
fn the_catalogue_names_every_capability_tool_and_only_known_ones() {
    let cited: Vec<&str> = catalog().features.iter().flat_map(|f| f.agent.iter().flat_map(|a| a.tools.iter().map(String::as_str))).collect();
    for tool in TOOL_NAMES {
        assert!(cited.contains(&tool), "{tool} n’est dans aucune capacité du catalogue");
    }
    let defined: Vec<String> = tools().iter().filter_map(|tool| tool["name"].as_str().map(str::to_string)).collect();
    assert_eq!(defined, TOOL_NAMES.map(str::to_string).to_vec());
    assert!(defaults().contains(&"db".to_string()) && !defaults().contains(&"meetings".to_string()));
    assert!(!checkable().contains(&"memory".to_string()), "la mémoire est à tous, sans case");
}
