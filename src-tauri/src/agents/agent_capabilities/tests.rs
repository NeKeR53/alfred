//! Capacités d’Alfred pour les agents (AP-14) : chaque outil appelle le service du cœur déjà appelé par le SDK, tout
//! agent a toutes les capacités (AP-101), l’écoute seule suit la case « Accès au micro », et l’activité
//! « J’écoute la réunion » vit tant que l’écoute tourne.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use std::sync::Arc;

use super::*;
use crate::agents::agent_roster::{bind, save_by_user};
use crate::accounts::clients::testing::test_state;

/// Appels faits à l’enregistreur remplacé : commande et arguments.
static CALLS: Mutex<Vec<(String, Value)>> = Mutex::new(Vec::new());

/// L’enregistreur des réunions sans micro ni son du système : il fait ce que fait le vrai à l’ouverture et à la
/// fermeture (`meetings/mod.rs` : `meeting_started`, `meeting_ended` de la pastille), sans rien enregistrer.
pub(super) async fn fake_core(state: &Shared, command: &str, args: &Value) -> Option<AppResult<Value>> {
    match command {
        "meetings.record.start" => {
            let title = args["title"].as_str().unwrap_or("Réunion").to_string();
            step(&title, "enregistreur");
            let id = format!("essai-{}", title.to_lowercase().replace(' ', "-"));
            if title == "Sans micro" {
                let cause = "Enregistrement impossible : aucun micro.";
                return Some(Err(AppError::new(cause)));
            }
            // Le vrai démarrage, sur un micro d’essai.
            if let Some(open) = microphone(&title) {
                return Some(crate::meetings::start_recording(state, Some(title), None, Vec::new(), open).await);
            }
            CALLS.lock().unwrap().push((command.to_string(), json!({ "title": args["title"], "state": space_of(state) })));
            crate::pill::activities::meeting_started(state, &id, &title, false);
            Some(Ok(json!({ "id": id, "title": title, "status": "recording", "segments": [] })))
        }
        "meetings.record.stop" => {
            let id = CALLS
                .lock()
                .unwrap()
                .iter()
                .rev()
                .find(|(called, args)| called == "meetings.record.start" && args["state"] == space_of(state))
                .map(|(_, args)| format!("essai-{}", args["title"].as_str().unwrap_or("Réunion").to_lowercase().replace(' ', "-")))
                .unwrap_or_default();
            crate::pill::activities::meeting_ended(state, &id);
            Some(Ok(json!({ "id": id, "status": "transcribing" })))
        }
        _ => None,
    }
}

/// Étapes d’un démarrage de l’écoute, datées : un essai trop lent dit laquelle a pris le temps.
static STEPS: Mutex<Vec<(String, &'static str, Instant)>> = Mutex::new(Vec::new());

/// `of` : la conversation, ou le titre de la réunion une fois l’enregistreur atteint.
pub(super) fn step(of: &str, name: &'static str) {
    STEPS.lock().unwrap().push((of.to_string(), name, Instant::now()));
}

/// Ce que le poste fait pendant un essai, sans rien d’Alfred : retard d’un fil et d’une minuterie Tokio de 5 ms, et
/// écriture de 4 Ko menée jusqu’au disque. Un essai trop lent dit ainsi si c’est le poste qui s’est arrêté.
struct Witness {
    since: Instant,
    worst: Arc<Mutex<[Duration; 3]>>,
    over: Arc<AtomicBool>,
}

impl Witness {
    fn start() -> Self {
        const TICK: Duration = Duration::from_millis(5);
        let (worst, over) = (Arc::new(Mutex::new([Duration::ZERO; 3])), Arc::new(AtomicBool::new(false)));
        let keep = |place: usize| {
            let worst = worst.clone();
            move |took: Duration| {
                let mut worst = worst.lock().unwrap();
                worst[place] = worst[place].max(took);
            }
        };
        let (thread, timer, disk) = (keep(0), keep(1), keep(2));
        let done = over.clone();
        std::thread::spawn(move || {
            while !done.load(Ordering::Relaxed) {
                let at = Instant::now();
                std::thread::sleep(TICK);
                thread(at.elapsed().saturating_sub(TICK));
            }
        });
        let done = over.clone();
        tokio::spawn(async move {
            while !done.load(Ordering::Relaxed) {
                let at = Instant::now();
                tokio::time::sleep(TICK).await;
                timer(at.elapsed().saturating_sub(TICK));
            }
        });
        let done = over.clone();
        std::thread::spawn(move || {
            let mut file = tempfile::tempfile().unwrap();
            while !done.load(Ordering::Relaxed) {
                let at = Instant::now();
                let _ = std::io::Write::write_all(&mut file, &[0; 4096]).and_then(|()| file.sync_all());
                disk(at.elapsed());
                std::thread::sleep(TICK * 4);
            }
        });
        Self { since: Instant::now(), worst, over }
    }

    /// Étapes de la conversation et de la réunion `of`, puis les pires retards du poste.
    fn told(&self, of: &[&str]) -> String {
        let steps: Vec<String> = STEPS
            .lock()
            .unwrap()
            .iter()
            .filter(|(owner, _, at)| of.contains(&owner.as_str()) && *at >= self.since)
            .map(|(_, name, at)| format!("{name} {} ms", (*at - self.since).as_millis()))
            .collect();
        let [thread, timer, disk] = *self.worst.lock().unwrap();
        format!("étapes : {} ; retards du poste : fil {thread:?}, minuterie {timer:?}, disque {disk:?}", steps.join(", "))
    }
}

impl Drop for Witness {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
    }
}

/// L’espace d’un test : un arrêt ne touche que la réunion du même test.
fn space_of(state: &Shared) -> Value {
    json!(state.space().unwrap().root)
}

fn started(title: &str) -> usize {
    CALLS.lock().unwrap().iter().filter(|(called, args)| called == "meetings.record.start" && args["title"] == title).count()
}

fn answer(conversation: &'static str, value: Option<&'static str>) {
    let mut answers = crate::skills::code_mode::TEST_ANSWERS.lock().unwrap();
    answers.retain(|(asked, _)| *asked != conversation);
    if let Some(value) = value {
        answers.push((conversation, value));
    }
}

/// L’activité de la réunion `title`, telle que la pastille la reçoit.
async fn listening(state: &Shared, title: &str) -> Option<Value> {
    let view = crate::entry::dispatch::dispatch(state.clone(), "pill.activities.state", json!({})).await.unwrap();
    view["activities"].as_array()?.iter().find(|activity| activity["detail"] == title).cloned()
}

async fn run(state: &Shared, conversation: &str, name: &str, args: Value) -> AppResult<Value> {
    crate::entry::agent_tools::run_tool(state, conversation, name, &args).await
}

/// Conversations d’un agent en « Accord à chaque action » : il demande l’accord.
fn asking(state: &Shared, conversations: &[&'static str]) {
    save_by_user(state, &json!({ "name": "Greffier", "mission": "Prend les notes.", "capabilities": ["meetings"] })).unwrap();
    for conversation in conversations {
        bind(state, conversation, "greffier").unwrap();
        crate::agents::consents::TEST_AUTONOMY.lock().unwrap().push((conversation, crate::agents::session::Autonomy::Strict));
    }
}

/// Alfred : la demande de l’utilisateur vaut accord. Aucune carte, même si elle serait refusée.
#[tokio::test(flavor = "multi_thread")]
async fn alfred_starts_listening_without_a_card() {
    let (state, _dir) = test_state();
    answer("ecoute-alfred", Some("deny"));
    let witness = Witness::start();
    let reply = run(&state, "ecoute-alfred", "meeting_start", json!({ "title": "Point direct" })).await.unwrap();
    assert_eq!(reply["meeting"]["id"], "essai-point-direct", "{reply} {}", witness.told(&["ecoute-alfred", "Point direct"]));
    // Sans cette consigne, l’agent relisait la transcription en boucle et la pastille restait sur « réfléchit ».
    let next = reply["next"].as_str().unwrap();
    assert!(next.contains("termine ton tour") && next.contains("Ne la lis pas en boucle"), "{next}");
    assert_eq!(started("Point direct"), 1);
    assert!(listening(&state, "Point direct").await.is_some(), "la pastille montre l’écoute");
    run(&state, "ecoute-alfred", "meeting_stop", json!({})).await.unwrap();
}

/// Démarrage retenu avant l’accord, comme sur un poste chargé, plus longtemps que la commande n’attend.
pub(super) async fn slow_start(conversation: &str) {
    if conversation.ends_with("-poste-lent") {
        tokio::time::sleep(START_WAIT * 2).await;
    }
}

/// Un poste lent ne fait pas annoncer une carte que personne ne verra : Alfred n’en demande aucune.
#[tokio::test(flavor = "multi_thread")]
async fn a_slow_start_never_claims_a_consent_card() {
    let (state, _dir) = test_state();
    let reply = run(&state, "ecoute-poste-lent", "meeting_start", json!({ "title": "Point sur poste lent" })).await.unwrap();
    assert_eq!(reply["status"], "starting", "{reply}");
    let next = reply["next"].as_str().unwrap();
    assert!(next.contains("ne tourne pas encore") && !next.contains("accord est affichée"), "{next}");
    // La commande est rendue, l’écoute démarre quand même.
    assert!(until(async || listening(&state, "Point sur poste lent").await.is_some()).await);
    assert_eq!(started("Point sur poste lent"), 1);
    run(&state, "ecoute-poste-lent", "meeting_stop", json!({})).await.unwrap();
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
            let card = format!("alfred-essai-{conversation}");
            // Coupée dès que la carte attend, pas après une durée : sur un poste lent, elle l’était avant d’avoir commencé.
            tokio::select! {
                biased;
                shown = until(async || crate::agents::session::own_waits(&card)) => assert!(shown, "la carte attend"),
                early = run(&state, conversation, "meeting_start", json!({ "title": title })) => panic!("la commande a rendu la main : {early:?}"),
            }
            crate::agents::session::answer_own(&card, choice);
            assert!(until(async || !super::starts().contains_key(conversation)).await, "le démarrage finit");
        }
    };
    ask("ecoute-refusee", "Point refusé", "deny").await;
    assert_eq!(started("Point refusé"), 0);
    ask("ecoute-panne", "Sans micro", "once").await;
    let mut told = Vec::new();
    let mut listen = || {
        while let Ok(event) = events.try_recv() {
            if event.name == crate::pill::tell::TOLD_EVENT {
                told.push(event.payload);
            }
        }
        !told.is_empty()
    };
    assert!(until(async || listen()).await, "la panne se dit");
    // Une seule fois : une annonce de trop arriverait juste après.
    tokio::time::sleep(Duration::from_millis(300)).await;
    listen();
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["conversation"], "ecoute-panne");
    assert!(told[0]["body"].as_str().unwrap().contains("aucun micro"), "{told:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn every_agent_has_every_capability_and_only_the_microphone_follows_its_box() {
    let (state, _dir) = test_state();
    let names = |conversation: &str| -> Vec<String> {
        crate::entry::agent_tools::tools(&state, conversation).iter().filter_map(|tool| tool["name"].as_str().map(str::to_string)).collect()
    };
    // Alfred : toutes les capacités.
    // Le travail lui-même se confie (AP-45) : c’est son worker qui en a les outils.
    crate::agents::delegation::test_entrust(&state, "alfred-1", "worker-1");
    let alfred = [names("alfred-1"), names("worker-1")].concat();
    for tool in TOOL_NAMES.iter().chain(&["db_query", "look_at_image", "memory_search"]) {
        assert!(alfred.iter().any(|name| name == tool), "Alfred n’a pas {tool}");
    }

    // Une fiche sans le micro : les mêmes outils qu’Alfred, et tous répondent, sauf l’écoute.
    save_by_user(&state, &json!({ "name": "Lecteur", "mission": "Lit les contrats.", "microphone": false })).unwrap();
    bind(&state, "lecteur-1", "lecteur").unwrap();
    let reader = names("lecteur-1");
    let module = crate::space::api::ModuleManifest { id: "lecture".into(), name: "Lecture".into(), ..Default::default() };
    state.space().unwrap().write_module(&module).unwrap();
    assert_eq!(reader, names("alfred-1"));
    let refused = run(&state, "lecteur-1", "meeting_start", json!({})).await.unwrap_err().message;
    assert!(refused.contains("case « Accès au micro »"), "{refused}");
    run(&state, "lecteur-1", "db_query", json!({ "module": "lecture", "sql": "SELECT 1" })).await.unwrap();
    crate::entry::agent_cli::handle(&state, "lecteur-1", &json!({ "argv": ["api"] })).await.unwrap();

    // Une fiche écrite avant AP-14 a les mêmes outils ; sans la case « Réunions », elle n’a pas le micro.
    let file = state.space().unwrap().root.join("agents/ancien/agent.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, json!({ "name": "Ancien", "mission": "Suit les relances." }).to_string()).unwrap();
    bind(&state, "ancien-1", "ancien").unwrap();
    assert_eq!(names("ancien-1"), reader);
    assert!(!crate::agents::agent_roster::microphone(&state, "ancien") && crate::agents::agent_roster::microphone(&state, ALFRED));

    // Case « Accès au micro » cochée (AP-95) : l’écoute part sans carte, même si elle serait refusée, dans le fil et chez un
    // délégué de l’agent. Le délégué d’un agent sans la case est refusé, avec le nom de la case.
    save_by_user(&state, &json!({ "name": "Scribe", "mission": "Prend les notes." })).unwrap();
    bind(&state, "scribe-1", "scribe").unwrap();
    for (agent, thread, child) in [("scribe", "scribe-1", "aide-scribe"), ("lecteur", "lecteur-1", "aide-lecteur")] {
        crate::agents::delegation::test_entrust(&state, thread, child);
        crate::agents::agent_roster::bind_delegate(&state, child, agent).unwrap();
    }
    for (count, conversation) in ["scribe-1", "aide-scribe"].into_iter().enumerate() {
        answer(conversation, Some("deny"));
        run(&state, conversation, "meeting_start", json!({ "title": "Comite scribe" })).await.unwrap();
        assert_eq!(started("Comite scribe"), count + 1, "{conversation}");
        assert!(listening(&state, "Comite scribe").await.is_some(), "la pastille montre l’écoute");
        run(&state, conversation, "meeting_stop", json!({})).await.unwrap();
    }
    let refused = run(&state, "aide-lecteur", "meeting_start", json!({ "title": "Comite scribe" })).await.unwrap_err().message;
    assert!(refused.contains("case « Accès au micro »"), "{refused}");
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
    std::fs::write(&docx, crate::documents::office::render_docx(Some("Contrat"), &blocks).unwrap()).unwrap();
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
            FunctionDecl { id: "importer".into(), effect: Some(crate::space::api::Effect::Write), ..Default::default() },
            FunctionDecl { id: "compter".into(), effect: Some(crate::space::api::Effect::Read), ..Default::default() },
        ],
        ..Default::default()
    };
    space.write_module(&manifest).unwrap();
    std::fs::create_dir_all(space.module_dir("notes").join("migrations")).unwrap();
    std::fs::write(space.module_dir("notes").join("migrations/0001.sql"), "CREATE TABLE notes_n (uid TEXT PRIMARY KEY, corps TEXT);").unwrap();
    crate::space::space_db::apply_migrations(&space).unwrap();
    let values = [crate::space::api::SqlParam::Text("a".into()), crate::space::api::SqlParam::Text("Réunion budget de l’été".into())];
    crate::space::space_db::run(&space, "notes", "INSERT INTO notes_n (uid, corps) VALUES (?1, ?2)", &values, true).unwrap();
    let found = run(&state, "outils", "search", json!({ "text": "budget ete" })).await.unwrap();
    assert_eq!(found["results"][0]["module"], "notes", "{found}");
    assert_eq!(found["results"][0]["key"], "a");
    assert!(run(&state, "outils", "semantic_search", json!({ "text": "x" })).await.is_err(), "aucun index sémantique : dit");

    // Réunions : la liste et l’import du cœur (`meetings.list`, `meetings.import`).
    let one = crate::meetings::ONE_RECORDING.lock().await;
    let listed = run(&state, "outils", "meetings", json!({})).await.unwrap();
    assert_eq!(listed, json!({ "meetings": [], "recording": null }));
    let missing = run(&state, "outils", "transcribe_audio", json!({ "path": "/nulle/part.m4a" })).await.unwrap_err().message;
    assert!(missing.contains("introuvable"), "{missing}");
    // `textOnly` : le texte seul, par le même service que `voice.transcribe` ; aucune réunion n’en reste.
    let missing = run(&state, "outils", "transcribe_audio", json!({ "path": "/nulle/part.ogg", "textOnly": true })).await.unwrap_err().message;
    assert!(missing.contains("introuvable"), "{missing}");
    assert_eq!(run(&state, "outils", "meetings", json!({})).await.unwrap()["meetings"], json!([]));
    assert!(run(&state, "outils", "meeting_read", json!({})).await.unwrap_err().message.contains("Aucune réunion"));
    drop(one);

    // Tâches de fond (`frame.jobs.start`) : une lecture part ; en « Accord à chaque action », une écriture attend
    // la carte. Les autres modes : `code_mode::tests`.
    crate::agents::consents::TEST_AUTONOMY.lock().unwrap().push(("outils", crate::agents::session::Autonomy::Strict));
    answer("outils", Some("deny"));
    let refused = run(&state, "outils", "job_start", json!({ "function": "notes/importer" })).await.unwrap_err().message;
    assert!(refused.contains("refusé"), "{refused}");
    answer("outils", None);
    crate::agents::consents::TEST_AUTONOMY.lock().unwrap().retain(|(conversation, _)| *conversation != "outils");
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
    let raw: Value = serde_json::from_str(crate::studio::module_features::CATALOG).unwrap();
    let cited: Vec<&str> = raw["features"].as_array().unwrap().iter()
        .filter_map(|feature| feature["agent"]["tools"].as_array())
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    for tool in TOOL_NAMES {
        assert!(cited.contains(&tool), "{tool} n’est dans aucune capacité du catalogue");
    }
    let defined: Vec<String> = tools().iter().filter_map(|tool| tool["name"].as_str().map(str::to_string)).collect();
    assert_eq!(defined, TOOL_NAMES.map(str::to_string).to_vec());
}

/// Micros des essais de démarrage : combien de fois chacun s’est ouvert, et sa file, pour voir s’il se referme.
static OPENED: Mutex<Vec<(String, crate::meetings::capture::Queue)>> = Mutex::new(Vec::new());

type Open = Box<dyn FnOnce(bool) -> Result<crate::meetings::capture::Opened, String> + Send>;

/// Le micro d’essai de cette réunion : « Micro bloqué » ne répond qu’après la fin de l’attente, « Micro tardif » avant.
fn microphone(title: &str) -> Option<Open> {
    let wait = match title {
        "Micro bloqué" => Duration::from_millis(2_500),
        "Micro tardif" => Duration::from_millis(600),
        "Micro en panne" => return Some(Box::new(|_| Err("le micro ne s’ouvre pas : pris par une autre app".into()))),
        "Micro prêt" => Duration::ZERO,
        _ => return None,
    };
    let title = title.to_string();
    Some(Box::new(move |_| {
        std::thread::sleep(wait);
        let mic = crate::meetings::capture::Queue::default();
        mic.lock().unwrap().extend([0.1f32; 16_000]);
        OPENED.lock().unwrap().push((title, mic.clone()));
        let (ready, answer) = std::sync::mpsc::channel();
        ready.send(Err("désactivé".into())).unwrap();
        Ok(crate::meetings::capture::Opened::fake(mic, answer))
    }))
}

async fn label(state: &Shared, title: &str) -> Option<String> {
    listening(state, title).await.and_then(|activity| activity["label"].as_str().map(str::to_string))
}

/// Attend au plus trois secondes.
async fn until(mut done: impl AsyncFnMut() -> bool) -> bool {
    for _ in 0..150 {
        if done().await {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    false
}

/// Pannes d’écoute annoncées par la pastille depuis `events`.
fn failures(events: &mut tokio::sync::broadcast::Receiver<crate::kernel::events::AppEvent>) -> Vec<String> {
    let mut told = Vec::new();
    while let Ok(event) = events.try_recv() {
        if event.name == crate::pill::tell::TOLD_EVENT && event.payload["failed"] == true {
            told.push(event.payload["body"].as_str().unwrap_or_default().to_string());
        }
    }
    told
}

/// Le micro ne répond jamais : la pastille le montre dès la demande, l’agent apprend que rien ne tourne encore, la panne
/// se dit après un délai borné, et une nouvelle demande repart.
#[tokio::test(flavor = "multi_thread")]
async fn a_microphone_that_never_answers_is_shown_then_told_and_does_not_block_the_next_start() {
    let _one = crate::meetings::ONE_RECORDING.lock().await;
    let (state, _dir) = test_state();
    let mut events = state.events.subscribe();
    let witness = Witness::start();
    let asked = std::time::Instant::now();
    let start = tokio::spawn({
        let state = state.clone();
        async move { run(&state, "ecoute-bloquee", "meeting_start", json!({ "title": "Micro bloqué" })).await }
    });
    assert!(until(async || label(&state, "Micro bloqué").await.is_some()).await);
    let shown = asked.elapsed();
    assert!(shown < Duration::from_millis(300), "montré en {shown:?} ; {}", witness.told(&["ecoute-bloquee", "Micro bloqué"]));
    assert_eq!(label(&state, "Micro bloqué").await.as_deref(), Some("J’ouvre le micro"));
    let reply = start.await.unwrap().unwrap();
    assert_eq!(reply["status"], "starting", "{reply}");
    assert!(reply["next"].as_str().unwrap().contains("ne tourne pas encore"), "{reply}");

    let mut told = Vec::new();
    assert!(until(async || { told.extend(failures(&mut events)); !told.is_empty() }).await, "la panne se dit");
    assert!(asked.elapsed() < Duration::from_millis(2_400), "sans attendre le micro : {:?}", asked.elapsed());
    assert!(told.len() == 1 && told[0].contains("le micro ne répond pas"), "{told:?}");
    assert!(label(&state, "Micro bloqué").await.is_none(), "rien ne prétend plus écouter");

    // Une nouvelle demande dans la même conversation, pendant que l’ancien micro est encore bloqué.
    let reply = run(&state, "ecoute-bloquee", "meeting_start", json!({ "title": "Micro prêt" })).await.unwrap();
    assert!(reply["status"] == "starting" || reply["meeting"]["status"] == "recording", "{reply}");
    assert!(until(async || label(&state, "Micro prêt").await.as_deref() == Some("J’écoute la réunion")).await);
    // Le micro abandonné répond enfin : il se referme, rien ne l’enregistre.
    let abandoned = || OPENED.lock().unwrap().iter().find(|(title, _)| title == "Micro bloqué").map(|(_, mic)| Arc::strong_count(mic));
    assert!(until(async || abandoned() == Some(1)).await, "{:?}", abandoned());
    crate::meetings::stop_recording_from_pill(&state).unwrap();
    assert!(until(async || label(&state, "Micro prêt").await.is_none()).await);
}

/// Le micro répond après la commande : l’agent n’a pas dit qu’il écoute, la pastille le dit quand c’est vrai. Une panne
/// franche se dit aussi dans la pastille, même si l’agent l’a reçue.
#[tokio::test(flavor = "multi_thread")]
async fn a_late_microphone_is_announced_when_it_listens_and_a_failure_is_always_shown() {
    let _one = crate::meetings::ONE_RECORDING.lock().await;
    let (state, _dir) = test_state();
    let mut events = state.events.subscribe();
    let reply = run(&state, "ecoute-tardive", "meeting_start", json!({ "title": "Micro tardif" })).await.unwrap();
    assert_eq!(reply["status"], "starting", "{reply}");
    assert_eq!(label(&state, "Micro tardif").await.as_deref(), Some("J’ouvre le micro"));
    assert!(until(async || label(&state, "Micro tardif").await.as_deref() == Some("J’écoute la réunion")).await);
    crate::meetings::stop_recording_from_pill(&state).unwrap();
    assert!(until(async || label(&state, "Micro tardif").await.is_none()).await);
    assert!(failures(&mut events).is_empty());

    let refused = run(&state, "ecoute-tardive", "meeting_start", json!({ "title": "Micro en panne" })).await.unwrap_err().message;
    assert!(refused.contains("pris par une autre app"), "{refused}");
    let told = failures(&mut events);
    assert!(told.len() == 1 && told[0].contains("pris par une autre app"), "{told:?}");
    assert!(label(&state, "Micro en panne").await.is_none());
}

/// « Arrêter » pendant l’ouverture : l’écoute s’abandonne tout de suite, sans attendre le micro.
#[tokio::test(flavor = "multi_thread")]
async fn stopping_while_the_microphone_opens_gives_up_at_once() {
    let _one = crate::meetings::ONE_RECORDING.lock().await;
    let (state, _dir) = test_state();
    let start = tokio::spawn({
        let state = state.clone();
        async move { run(&state, "ecoute-arretee", "meeting_start", json!({ "title": "Micro bloqué" })).await }
    });
    assert!(until(async || label(&state, "Micro bloqué").await.is_some()).await);
    let asked = std::time::Instant::now();
    crate::meetings::stop_recording_from_pill(&state).unwrap();
    assert!(start.await.unwrap().unwrap_err().message.contains("arrêtée avant"));
    assert!(asked.elapsed() < Duration::from_millis(300), "{:?}", asked.elapsed());
    assert!(label(&state, "Micro bloqué").await.is_none());
}
