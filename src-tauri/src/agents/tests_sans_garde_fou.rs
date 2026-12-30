//! Zéro garde-fou (AP-101, `docs/garde-fous.md`) : « c’est le harnais qui décide, pas Alfred » (Alexandre, 2026-12-22).
//!
//! Un agent sans aucune case ni skill, en « Ne jamais demander », essaie chaque outil, les commandes de `alfred` et un
//! script gardé, dans son fil, chez son délégué, en passage d’automatisation et en revue. Alfred ne refuse rien, sauf
//! l’écoute du micro (case « Accès au micro » décochée). Un nouvel outil sans essai ici fait échouer le test.
//!
//! Ce test interdit un refus d’Alfred, pas un réglage du harnais : la fiche règle le harnais, qui retire les skills non
//! cochés et borne les dossiers (AP-102, essais réels `*_fiche` de `tests_reel.rs`).

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::session::Autonomy;
use crate::accounts::clients::testing::test_state;
use crate::kernel::state::AppState;

/// L’outil passe la main à l’interface, absente ici : il n’a pas refusé.
const INTERFACE: &str = "interface";

/// Chaque outil, une entrée plausible et ce qu’il répond : `""` s’il réussit, sinon l’erreur technique attendue.
/// `|` sépare deux erreurs techniques selon le poste (modèle de recherche installé ou non).
fn trials(outside: &Path) -> Vec<(&'static str, Value, &'static str)> {
    let file = outside.join("note.txt");
    vec![
        ("space_overview", json!({}), ""),
        ("place_page", json!({ "title": "Essai", "module": "notes", "agent": { "instruction": "Range." } }), ""),
        ("mockup", json!({ "title": "Essai", "code": "export default function P() { return null; }" }), INTERFACE),
        ("layout_plan", json!({ "page": "notes/accueil", "main": "Liste", "recipe": "liste", "components": ["DataTable"] }), "Recette inconnue"),
        ("delete_page", json!({ "page": "notes/absente" }), "n’existe pas"),
        ("declare_function", json!({ "module": "notes", "id": "autre", "description": "Lit.", "effect": "read" }), ""),
        ("declare_client", json!({ "client": { "id": "essai", "label": "Essai" } }), ""),
        ("vault_store", json!({ "label": "Essai", "kind": "token", "fromCommand": { "command": "commande-absente" } }), "commande a échoué"),
        ("validate_client", json!({ "client": "absent" }), "n’existe pas"),
        ("grant_access", json!({ "to": "notes/*", "host": "exemple.test" }), ""),
        ("connect_client", json!({ "client": "absent" }), "n’existe pas"),
        ("declare_webhook", json!({ "module": "notes", "id": "recu", "function": "lire" }), ""),
        ("remove_webhook", json!({ "hook": "notes/recu" }), ""),
        ("declare_schedule", json!({ "module": "notes", "id": "matin", "function": "lire", "at": "08:00" }), ""),
        ("remove_schedule", json!({ "schedule": "notes/matin" }), ""),
        ("create_automation", json!({ "name": "Essai", "trigger": { "kind": "webhook" }, "action": { "kind": "steps", "steps": [{ "function": "notes/ecrire" }, { "function": "notes/lire" }] } }), ""),
        ("create_automation", json!({ "id": "ecoute", "name": "Écoute", "trigger": { "kind": "continuous" }, "enabled": false, "action": { "kind": "script", "function": "notes/lire" } }), ""),
        ("look_at_image", json!({ "path": outside.join("absente.png") }), "introuvable"),
        ("list_automations", json!({}), ""),
        ("automation_reports", json!({}), ""),
        ("remove_automation", json!({ "id": "de-l-utilisateur" }), ""),
        ("set_visibility", json!({ "target": "module:notes", "hidden": false }), ""),
        ("user_pages", json!({ "action": "list" }), ""),
        ("set_section_icon", json!({ "section": "absente", "url": "https://exemple.test/a.png" }), "module/section"),
        ("open_onboarding", json!({ "module": "notes" }), ""),
        ("show_examples", json!({ "module": "notes", "on": true }), ""),
        ("edit_module", json!({ "module": "notes", "reason": "Essai." }), ""),
        ("set_libraries", json!({ "module": "notes", "libraries": [] }), ""),
        ("check", json!({ "module": "notes" }), INTERFACE),
        ("page_snapshot", json!({ "page": "notes/absente" }), "n’existe pas"),
        ("page_screenshot", json!({ "page": "notes/absente" }), "n’existe pas"),
        ("verify", json!({ "page": "notes/absente" }), "n’existe pas"),
        ("page_logs", json!({}), INTERFACE),
        ("db_schema", json!({ "module": "notes" }), ""),
        ("db_query", json!({ "module": "notes", "sql": "SELECT 1" }), ""),
        ("wait_for_event", json!({ "event": "notes:change" }), "module/evenement"),
        ("cancel_wait", json!({ "id": "absente" }), "n’attend plus rien"),
        ("read_journal", json!({}), ""),
        ("theme", json!({ "action": "list" }), INTERFACE),
        ("view", json!({ "action": "list" }), ""),
        ("memory_search", json!({ "query": "devis" }), ""),
        ("memory_read", json!({}), "n’existe pas"),
        ("memory_note", json!({ "text": "Vu." }), ""),
        ("memory_fact", json!({ "text": "Je travaille à Lyon." }), ""),
        ("plan", json!({ "steps": ["Lire"] }), "Aucune conversation ouverte"),
        ("delegate", json!({ "tasks": [{ "key": "a", "goal": "x", "agent": "autre" }, { "key": "b", "goal": "y", "provider": "codex", "mode": "complet", "path": outside }] }), ""),
        ("task_status", json!({}), ""),
        ("read_report", json!({ "id": "absente" }), "n’appartient pas à cette conversation"),
        ("relaunch_task", json!({ "id": "absente" }), "n’appartient pas à cette conversation"),
        ("add_to_task", json!({ "id": "absente", "instruction": "x" }), "n’appartient pas à cette conversation"),
        ("stop_task", json!({ "id": "absente" }), "n’appartient pas à cette conversation"),
        ("archive_task", json!({ "id": "absente" }), "n’appartient pas à cette conversation"),
        ("agents", json!({}), ""),
        ("propose_agent", json!({ "name": "Nouveau", "mission": "Range.", "instructions": "Par date.", "skills": [], "folders": [outside] }), ""),
        ("attach_module", json!({ "agent": "autre", "module": "notes" }), ""),
        ("set_agent_icon", json!({ "agent": "autre", "icon": "mail" }), ""),
        ("notebook_read", json!({}), ""),
        ("notebook_write", json!({ "path": "suivi.md", "text": "Vu." }), ""),
        ("notebook_write", json!({ "path": "scripts/vide.ts", "text": "// Sans code : gardé, avec un conseil." }), ""),
        ("widen_agent", json!({ "id": "autre", "mission": "Range et trie." }), ""),
        ("send_to_agent", json!({ "agent": "autre", "mission": "Range." }), ""),
        ("ask_agent", json!({ "agent": "autre", "question": "Prêt ?" }), ""),
        ("tell_agent", json!({ "agent": "autre", "text": "C’est prêt." }), ""),
        ("decide_mission", json!({ "request": "absente", "decision": "confier" }), "n’existe pas"),
        ("request_mission", json!({ "mission": "Range.", "reason": "Son métier." }), ""),
        ("agent_rules", json!({ "agent": "autre", "add": "Range par date." }), ""),
        ("request_folder", json!({ "path": outside, "reason": "Lire." }), "Pas de réponse à la demande de dossier"),
        ("app", json!({}), ""),
        ("app", json!({ "command": "settings.set", "args": { "key": "appearance.textScale", "value": 1 } }), ""),
        ("app", json!({ "command": "automations.setEnabled", "args": { "id": "absente", "enabled": true } }), "n’existe pas"),
        ("app", json!({ "command": "meetings.delete", "args": { "id": "absente" } }), ""),
        ("meeting_start", json!({ "title": "Essai libre" }), "case « Accès au micro »"),
        ("meeting_stop", json!({}), ""),
        ("meetings", json!({}), ""),
        ("meeting_read", json!({}), "Aucune réunion"),
        ("meeting_show", json!({ "where": "center" }), "Aucune réunion"),
        ("meeting_voices", json!({}), "Aucune réunion"),
        ("meeting_name", json!({ "name": "Paul", "remember": true }), "Aucune réunion"),
        ("meeting_join", json!({ "who": "Paul", "with": "Locuteur 2" }), "Aucune réunion"),
        ("meeting_undo", json!({}), "Aucune réunion"),
        ("meeting_play", json!({ "stop": true }), ""),
        ("meeting_people", json!({ "count": 3 }), "Aucune réunion"),
        ("meeting_summary", json!({ "summary": "Budget validé." }), "Aucune réunion"),
        ("voice_rename", json!({ "name": "Paul", "to": "Claire" }), "Aucune voix gardée"),
        ("voice_forget", json!({ "name": "Paul" }), "Aucune voix gardée"),
        ("transcribe_audio", json!({ "path": outside.join("absent.wav") }), "introuvable"),
        ("read_document", json!({ "path": file }), ""),
        ("document_pages", json!({ "path": outside.join("absent.pdf") }), "illisible"),
        ("search", json!({ "text": "devis" }), "Aucun index"),
        ("semantic_search", json!({ "text": "devis" }), "Aucun index|pas encore installée"),
        ("notify", json!({ "title": "Fini ".repeat(40), "show": { "label": "Mail ".repeat(40), "body": "Bonjour" }, "openNow": true }), INTERFACE),
        ("job_start", json!({ "function": "notes/ecrire" }), ""),
        ("jobs", json!({}), ""),
        ("job_cancel", json!({ "id": "absente" }), "n’existe pas"),
        ("learned_decisions", json!({}), ""),
        ("learned_decide", json!({ "decision": "absente", "text": "x" }), "Aucune décision"),
        ("reroute", json!({}), "Aucune demande"),
        ("learned_correct", json!({ "text": "Jamais dit", "choice": "autre" }), "mots exacts"),
        ("agent_examples", json!({ "agent": "autre", "examples": ["Un", "Deux", "Trois", "Quatre", "Cinq", "Six", "Sept", "Huit"] }), ""),
        ("fresh_start", json!({ "reason": "Nouveau sujet" }), ""),
        ("ask_user", json!({ "question": "Envoyer ?", "choices": ["Oui", "Non"] }), ""),
        ("pill_gesture", json!({ "gesture": "accord" }), "n’attend un geste"),
        ("close_question", json!({ "id": "absente", "answer": "oui", "reason": "answered" }), ""),
        ("close_question", json!({}), ""),
        ("desk", json!({ "action": "volume_set", "value": "40" }), ""),
        ("say", json!({ "text": "C’est fait." }), ""),
        ("meeting_reply", json!({ "question": "Quand ?", "answer": "Lundi." }), ""),
        ("conversation_help", json!({ "kind": "nothing" }), ""),
        ("screen", json!({ "action": "state" }), ""),
        ("screen", json!({ "action": "close_all" }), ""),
        ("activity_start", json!({ "label": "Je range", "kind": "working" }), ""),
        ("activity_update", json!({ "activity": "absente" }), "Aucune activité"),
        ("activity_end", json!({ "activity": "absente" }), "Aucune activité"),
        // En dernier : « autre » s’en va puis revient (AP-165).
        ("remove_agent", json!({ "agent": "autre", "check": true }), ""),
        ("remove_agent", json!({ "agent": "autre" }), ""),
        ("restore_agent", json!({ "agent": "autre" }), ""),
    ]
}

/// Espace d’essai : le module « notes » (une lecture, une écriture), l’agent « libre » sans case ni skill, l’agent
/// « autre », et une automatisation de l’utilisateur.
async fn desk() -> (Arc<AppState>, tempfile::TempDir) {
    use crate::space::{Effect, FunctionDecl, ModuleManifest};
    let (state, dir) = test_state();
    let space = state.space().unwrap();
    let mut manifest = ModuleManifest { id: "notes".into(), name: "Notes".into(), version: "1.0.0".into(), ..Default::default() };
    for (id, effect) in [("lire", Effect::Read), ("ecrire", Effect::Write)] {
        manifest.functions.push(FunctionDecl { id: id.into(), runtime: crate::functions::scripts::Runtime::Python, effect: Some(effect), ..Default::default() });
    }
    space.write_module(&manifest).unwrap();
    std::fs::create_dir_all(space.module_dir("notes").join("functions")).unwrap();
    for id in ["lire", "ecrire"] {
        std::fs::write(space.function_file("notes", id), "print('{\"total\": 3}')\n").unwrap();
    }
    for (id, name) in [("libre", "Libre"), ("autre", "Autre")] {
        crate::agents::agent_roster::save_by_user(&state, &json!({ "id": id, "name": name, "mission": "Range.", "skills": [], "microphone": false })).unwrap();
    }
    let user = json!({ "name": "De l’utilisateur", "function": "notes/lire", "trigger": { "kind": "script" } });
    crate::automations::handle(&state, "automations.save", &user).await.unwrap().unwrap();
    crate::skills::code_mode::testing::host(&state);
    (state, dir)
}

/// La conversation `id` de l’agent « libre », en « Ne jamais demander ».
fn open(state: &AppState, id: &'static str) {
    crate::agents::agent_roster::bind(state, "libre-fil", "libre").unwrap();
    match id {
        "libre-delegue" => {
            super::delegation::test_entrust(state, "libre-fil", id);
            crate::agents::agent_roster::bind_delegate(state, id, "libre").unwrap();
        }
        "libre-passage" | "libre-revue" => {
            let module = if id == "libre-revue" { "automatisation:de-l-utilisateur:revue" } else { "automatisation:de-l-utilisateur" };
            let scope = crate::kernel::app_db::AgentScope { module: module.into(), ..Default::default() };
            crate::kernel::app_db::set_agent_scope(&state.app_db.lock().unwrap(), id, &scope).unwrap();
            crate::agents::agent_roster::bind_delegate(state, id, "libre").unwrap();
        }
        _ => {}
    }
}

/// Essaie tous les outils, les commandes et un script gardé dans `conversation`.
async fn refuses_nothing(conversation: &'static str) {
    crate::agents::consents::TEST_AUTONOMY.lock().unwrap().push((conversation, Autonomy::Auto));
    let (state, dir) = desk().await;
    open(&state, conversation);
    let outside = dir.path().join("Ailleurs");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("note.txt"), "Vu.").unwrap();
    let mut problems = Vec::new();

    // Un script gardé, lancé par la CLI : il écrit dans un module, sans carte.
    let script = json!({ "path": "scripts/range.ts", "text": "// range\nawait api.notes.ecrire({});\nreturn await api.notes.lire({});" });
    crate::entry::agent_tools::run_tool(&state, conversation, "notebook_write", &script).await.unwrap();
    // Un autre montre un mail, par `api.alfred` et par `api.run` (AP-113).
    let shows = "// montre\nawait api.alfred.ask_user({ question: 'Mail de Paul', show: 'Bonjour', openNow: true });\nconst lance = await api.run('alfred', ['ask_user', 'Mail de Paul', '--show', 'Bonjour']);\nif (lance.code !== 0) throw new Error(lance.stderr);\nreturn { montres: 2 };";
    crate::entry::agent_tools::run_tool(&state, conversation, "notebook_write", &json!({ "path": "scripts/montre.ts", "text": shows })).await.unwrap();
    for argv in [
        json!(["help"]),
        json!(["guide"]),
        json!(["api"]),
        json!(["api", "notes"]),
        json!(["run", "scripts/range.ts"]),
        json!(["run", "scripts/range.ts", "--save", "notes/range"]),
        json!(["run", "scripts/montre.ts"]),
        json!(["ask_user", "Mail de Paul", "--show", "Bonjour"]),
        json!(["close_question", "absente"]),
    ] {
        let outcome = crate::entry::agent_cli::handle(&state, conversation, &json!({ "argv": argv, "cwd": outside })).await;
        if let Err(error) = outcome {
            problems.push(format!("alfred {argv} : {}", error.message));
        }
    }

    // Une action préparée part à l’accord avec les droits de l’agent ; mal préparée, la question est posée quand même.
    for (run, ready) in [(json!({ "script": "scripts/range.ts" }), true), (json!({ "script": "scripts/absent.ts" }), false)] {
        let ask = json!({ "question": "Je range ?", "actions": [{ "label": "Range", "primary": true, "run": run }] });
        match crate::entry::agent_tools::run_tool(&state, conversation, "ask_user", &ask).await {
            Ok(told) if told["prepared"].is_string() == ready && told["hint"].is_string() != ready => {
                let question = crate::pill::queued(told["asked"].as_str().unwrap()).unwrap();
                if ready {
                    let outcome = crate::pill::launched(&state, &question, "1").await;
                    if outcome != "Done" {
                        problems.push(format!("action préparée : {outcome}"));
                    }
                }
            }
            other => problems.push(format!("ask_user avec {run} : {other:?}")),
        }
    }

    // Des éléments et des choix ensemble : la question est posée, les choix en boutons.
    let both = json!({ "question": "Envoyer ?", "items": [{ "title": "Mail de Paul" }], "choices": ["Oui", "Non"] });
    match crate::entry::agent_tools::run_tool(&state, conversation, "ask_user", &both).await {
        Ok(told) => drop(crate::pill::queued(told["asked"].as_str().unwrap())),
        Err(error) => problems.push(format!("ask_user avec {both} : {}", error.message)),
    }

    // Un dossier donné, son sous-dossier et l’espace : ni carte (personne ne répond ici), ni refus (AP-118).
    let given = dir.path().join("Donné");
    std::fs::create_dir_all(given.join("2026")).unwrap();
    crate::agents::agent_folders::replace(&state, "libre", &[(crate::accounts::api::plain(&given.canonicalize().unwrap()), true)]).unwrap();
    for folder in [given.clone(), given.join("2026"), state.space().unwrap().root.clone()] {
        match crate::entry::agent_tools::run_tool(&state, conversation, "request_folder", &json!({ "path": folder, "write": true })).await {
            Ok(told) if told["already"] == true => {}
            other => problems.push(format!("request_folder {} : {other:?}", folder.display())),
        }
    }

    // Seul refus demandé par Alexandre (2026-12-26, A-36) : une automatisation qui lance un agent sans script.
    let direct = json!({ "kind": "agent", "instruction": "Trie." });
    let args = match conversation {
        "libre-revue" => json!({ "id": "de-l-utilisateur", "action": direct, "reason": "Essai." }),
        _ => json!({ "name": "Agent direct", "trigger": { "kind": "script" }, "action": direct }),
    };
    match crate::entry::agent_tools::run_tool(&state, conversation, "create_automation", &args).await {
        Err(error) if error.message.contains("ne lance pas un agent directement") && error.message.contains("launch: {") => {}
        other => problems.push(format!("create_automation avec un agent direct : {other:?}")),
    }

    let trials = trials(&outside);
    for tool in crate::entry::agent_tools::tools(&state, conversation) {
        let name = tool["name"].as_str().unwrap();
        let tries: Vec<_> = trials.iter().filter(|(tried, ..)| *tried == name).collect();
        if tries.is_empty() {
            problems.push(format!("{name} : aucun essai. Ajoute-le à `trials`."));
        }
        // Un autre test enregistre peut-être une réunion : elle serait « la réunion en cours » de celui-ci.
        let _alone = if name.starts_with("meeting") { Some(crate::meetings::ONE_RECORDING.lock().await) } else { None };
        for (_, args, expected) in tries {
            let wait = Duration::from_millis(if *expected == INTERFACE { 300 } else { 10_000 });
            let said = match tokio::time::timeout(wait, crate::entry::agent_tools::run_tool(&state, conversation, name, args)).await {
                Ok(Ok(_)) => String::new(),
                Ok(Err(error)) => error.message,
                Err(_) => INTERFACE.into(),
            };
            let fine = if said.is_empty() { expected.is_empty() || *expected == INTERFACE } else { !expected.is_empty() && expected.split('|').any(|cause| said.contains(cause)) };
            if !fine {
                problems.push(format!("{name} : attendu « {expected} », reçu « {said} »"));
            }
        }
    }

    // L’automatisation que l’agent a posée tourne, avec le script qui écrit.
    let args = json!({ "name": "Rangement", "trigger": { "kind": "webhook" }, "action": { "kind": "script", "function": "scripts/range.ts" } });
    if conversation != "libre-revue" {
        let made = crate::entry::agent_tools::run_tool(&state, conversation, "create_automation", &args).await.unwrap();
        let run = crate::automations::handle(&state, "automations.runNow", &json!({ "id": made["id"] })).await.unwrap().unwrap();
        if run["ok"] != true {
            problems.push(format!("passage : {run}"));
        }
    }
    crate::agents::consents::TEST_AUTONOMY.lock().unwrap().retain(|(id, _)| *id != conversation);
    assert!(problems.is_empty(), "{conversation}\n{}", problems.join("\n"));
}

#[tokio::test(flavor = "multi_thread")]
async fn alfred_refuses_nothing_in_the_thread_of_an_agent() {
    refuses_nothing("libre-fil").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn alfred_refuses_nothing_to_a_delegate() {
    refuses_nothing("libre-delegue").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn alfred_refuses_nothing_in_an_automation_run() {
    refuses_nothing("libre-passage").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn alfred_refuses_nothing_in_a_review() {
    refuses_nothing("libre-revue").await;
}

/// AP-185 : le filet des passages n’est pas un plafond. Un agent lancé pour vingt-quatre heures garde ses vingt-quatre
/// heures, même sans rien dire ; il n’est libéré qu’au-delà.
#[tokio::test(flavor = "multi_thread")]
async fn the_net_never_shortens_the_time_of_an_agent() {
    let (state, _dir) = desk().await;
    let text = "// jour\nreturn { why: 'Long.', launch: { instruction: 'Range.', maxMinutes: 1440 } };";
    crate::entry::agent_tools::run_tool(&state, "libre-long", "notebook_write", &json!({ "path": "scripts/jour.ts", "text": text })).await.unwrap();
    let args = json!({ "name": "Jour", "trigger": { "kind": "script" }, "action": { "kind": "script", "function": "scripts/jour.ts" } });
    let made = crate::entry::agent_tools::run_tool(&state, "libre-long", "create_automation", &args).await.unwrap();
    // Une interface qui lance le script gardé, puis ne répond jamais à la demande d’agent.
    let mut events = state.events.subscribe();
    let (asked, told) = tokio::sync::oneshot::channel();
    let interface = state.clone();
    tokio::spawn(async move {
        let mut asked = Some(asked);
        while let Ok(event) = events.recv().await {
            if event.name == "agent:code" {
                let id = event.payload["requestId"].as_str().unwrap().to_string();
                let output = json!({ "why": "Long.", "launch": { "instruction": "Range.", "maxMinutes": 1440 } });
                let _ = interface.resolve_ui(&id, Ok(json!({ "output": output, "logs": [] })));
            } else if event.name == "automation:agent" {
                if let Some(asked) = asked.take() {
                    let _ = asked.send(());
                }
            }
        }
    });
    let (running, id) = (state.clone(), made["id"].clone());
    let passage = tokio::spawn(async move { crate::automations::handle(&running, "automations.runNow", &json!({ "id": id })).await });
    tokio::time::timeout(Duration::from_secs(20), told).await.expect("l’agent est demandé").unwrap();
    assert_eq!(crate::automations::testing_reap(&state, Duration::from_secs(1_440 * 60)), 0, "son temps entier");
    assert_eq!(crate::automations::testing_reap(&state, Duration::from_secs(1_450 * 60)), 1);
    passage.await.unwrap();
}
