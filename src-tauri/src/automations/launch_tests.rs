//! A-36 : le script décide, et `launch` fait partir l’agent. Les anciennes formes se lisent mais ne partent plus.

use crate::kernel::state::AppState;
use crate::kernel::space::Space;
use crate::automations::commands::from_args;
use crate::automations::adapters::store::lock_db;
use crate::automations::adapters::store::store;
use crate::automations::clock::tick;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::tests::{agent_requests, at, call, gives, journal, reports, serve, setup, simulated_ui, wait_for_run, wait_until};
use super::*;

fn mails() -> Value {
    let mails: Vec<Value> = (0..300).map(|n| json!({ "id": format!("m{n}"), "sujet": "Facture é « 12 »", "de": "paul@acme.fr" })).collect();
    json!({ "why": "3 nouveaux mails.", "launch": { "agent": "courrier", "instruction": "Prépare les réponses.", "context": { "mails": mails }, "maxMinutes": 7 } })
}

fn courrier(state: &Arc<AppState>) {
    crate::agents::agent_roster::save_by_user(state, &json!({ "id": "courrier", "name": "Courrier", "mission": "Traite les mails." })).unwrap();
}

async fn create(state: &Arc<AppState>, args: Value) -> String {
    call(state, "automations.save", args).await.unwrap()["id"].as_str().unwrap().to_string()
}

fn script(name: &str, function: &str) -> Value {
    json!({ "name": name, "trigger": { "kind": "script" }, "action": { "kind": "script", "function": function } })
}

async fn run_now(state: &Arc<AppState>, id: &str) -> Value {
    call(state, "automations.runNow", json!({ "id": id })).await.unwrap()
}

/// La dernière ligne de passage d’une automatisation (pas une ligne d’étape).
fn passage_line(state: &AppState, space: &Space, id: &str) -> Value {
    journal(state, space)
        .into_iter()
        .filter(|entry| entry["subject"] == json!(id) && entry["summary"].as_str().is_some_and(|summary| summary.contains(" → ")))
        .max_by_key(|entry| entry["id"].as_i64())
        .expect("ligne du passage")
}

fn one_shots(asked: &Arc<Mutex<Vec<(String, Value)>>>) -> usize {
    asked.lock().unwrap().iter().filter(|(name, _)| name == "automation:oneShot").count()
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_case_no_agent_and_no_model_and_the_reason_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let (state, space) = setup(dir.path());
    let asked = simulated_ui(&state);
    gives(&space, "releve", &json!({ "why": "Aucun nouveau mail." }));
    let id = create(&state, script("Relève", "outils/releve")).await;
    let ran = run_now(&state, &id).await;
    assert_eq!((&ran["ok"], &ran["output"]["why"]), (&json!(true), &json!("Aucun nouveau mail.")), "{ran}");
    assert!(agent_requests(&asked).is_empty() && one_shots(&asked) == 0);
    let line = passage_line(&state, &space, &id);
    assert_eq!(line["summary"], "exécution manuelle → script outils/releve — Agent non lancé : aucun nouveau mail.", "{line}");
    assert_eq!(line["detail"]["agent"], "Agent non lancé : aucun nouveau mail.");
    let report = reports(&state, &space, &id).remove(0);
    assert_eq!(report["agent"], "Agent non lancé : aucun nouveau mail.");
    assert!(report["text"].as_str().unwrap().contains("Agent non lancé : aucun nouveau mail."), "{report}");

    // Sans `why` ni `launch`, et avec `launch: null` : aucun agent, et cela se dit.
    for output in [json!({ "total": 0 }), json!({ "launch": null }), json!("fait")] {
        gives(&space, "releve", &output);
        assert_eq!(run_now(&state, &id).await["ok"], true, "{output}");
        assert_eq!(passage_line(&state, &space, &id)["detail"]["agent"], "Aucun agent lancé.", "{output}");
    }
    assert!(agent_requests(&asked).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_case_launches_one_agent_with_the_whole_context() {
    let dir = tempfile::tempdir().unwrap();
    let (state, space) = setup(dir.path());
    courrier(&state);
    let asked = simulated_ui(&state);
    gives(&space, "releve", &mails());
    let id = create(&state, script("Relève", "outils/releve")).await;
    let ran = run_now(&state, &id).await;
    assert_eq!(ran["output"]["message"], "Mail traité.", "{ran}");

    let requests = agent_requests(&asked);
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert_eq!((&request["agent"], &request["maxMinutes"], &request["stepData"]), (&json!("courrier"), &json!(7), &json!(true)));
    assert_eq!(request["context"], mails()["launch"]["context"]);
    assert!(request["text"].as_str().unwrap().starts_with("Prépare les réponses.\n\n"), "{request}");
    let conversation = request["conversation"].as_str().unwrap();
    assert_eq!(ran["output"]["conversation"], conversation);
    let scope = crate::kernel::app_db::agent_scope(&state.app_db.lock().unwrap(), conversation).unwrap().unwrap();
    assert_eq!(scope.module, format!("automatisation:{id}"));

    let line = passage_line(&state, &space, &id);
    assert_eq!(line["detail"]["agent"], "Agent lancé (Courrier) : 3 nouveaux mails.", "{line}");
    assert_eq!(line["detail"]["conversation"], conversation);
    let report = reports(&state, &space, &id).remove(0);
    assert_eq!((&report["conversation"], &report["agent"]), (&json!(conversation), &json!("Agent lancé (Courrier) : 3 nouveaux mails.")));
    let listed = call(&state, "automations.list", Value::Null).await.unwrap();
    assert_eq!(listed["automations"][0]["lastConversation"], conversation);

    // Sans agent nommé : Alfred, 15 minutes, aucune donnée sans `context`.
    gives(&space, "releve", &json!({ "why": "Un cas.", "launch": { "instruction": "Regarde." } }));
    run_now(&state, &id).await;
    let request = agent_requests(&asked).pop().unwrap();
    assert_eq!((&request["agent"], &request["maxMinutes"], &request["context"]), (&Value::Null, &json!(15), &Value::Null));
    assert_eq!(passage_line(&state, &space, &id)["detail"]["agent"], "Agent lancé (Alfred) : Un cas.");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_script_or_a_wrong_launch_starts_no_agent_and_warns() {
    let dir = tempfile::tempdir().unwrap();
    let (state, space) = setup(dir.path());
    let asked = simulated_ui(&state);
    let mut events = state.events.subscribe();
    let id = create(&state, script("Panne", "outils/boum")).await;
    assert_eq!(run_now(&state, &id).await["ok"], false);
    assert_eq!(passage_line(&state, &space, &id)["detail"]["agent"], "Aucun agent lancé.");
    let mut alerted = false;
    while let Ok(event) = events.try_recv() {
        alerted |= event.name == "automation:alert" && event.payload["kind"] == "failure";
    }
    assert!(alerted, "l’échec prévient (A-32)");

    for (output, expected) in [
        (json!({ "launch": { "instruction": "Trie." } }), "`launch` sans `why`"),
        (json!({ "why": "Un.", "launch": { "instruction": "Trie.", "model": "x" } }), "champ inconnu « model »"),
        (json!({ "why": "Un.", "launch": { "instruction": "Trie.", "agent": "fantome" } }), "L’agent « fantome » n’existe pas"),
        (json!({ "why": "Un.", "launch": { "instruction": "Trie.", "conversation": "disparue" } }), "a été supprimée"),
        (json!({ "why": "Un.", "launch": { "instruction": "Trie.", "page": { "reference": "outils/absente" } } }), "absente"),
    ] {
        gives(&space, "releve", &output);
        let id = create(&state, script(&format!("Relève {}", expected.len()), "outils/releve")).await;
        let ran = run_now(&state, &id).await;
        assert!(ran["error"].as_str().unwrap_or_default().contains(expected), "{expected} : {ran}");
        let said = passage_line(&state, &space, &id)["detail"]["agent"].as_str().unwrap().to_string();
        assert!(!said.starts_with("Agent lancé"), "{said}");
    }
    crate::accounts::clients::testing::invoke(&state, "ai.secret.setModule", json!({ "module": "outils", "secret": true })).await.unwrap();
    gives(&space, "releve", &json!({ "why": "Un.", "launch": { "instruction": "Trie." } }));
    for (name, action) in [
        ("Secret script", json!({ "kind": "script", "function": "outils/releve" })),
        ("Secret étapes", json!({ "kind": "steps", "steps": [{ "function": "outils/echo" }, { "function": "outils/releve" }] })),
    ] {
        let id = create(&state, json!({ "name": name, "trigger": { "kind": "script" }, "action": action })).await;
        let ran = run_now(&state, &id).await;
        assert!(ran["error"].as_str().unwrap().contains("Le module « outils » est secret"), "{ran}");
    }
    assert!(agent_requests(&asked).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn launch_is_read_only_from_the_last_step_that_ran() {
    let dir = tempfile::tempdir().unwrap();
    let (state, space) = setup(dir.path());
    let asked = simulated_ui(&state);
    let case = json!({ "why": "Un.", "launch": { "instruction": "Trie.", "context": [1] } });
    gives(&space, "cas", &case);
    gives(&space, "rien", &json!({ "why": "Rien." }));
    let steps = |list: Value| json!({ "kind": "steps", "steps": list });
    // Au milieu : erreur claire, aucun agent, l’étape d’après ne part pas.
    let id = create(&state, json!({ "name": "Milieu", "trigger": { "kind": "script" },
        "action": steps(json!([{ "function": "outils/cas" }, { "capability": "shell.notify", "input": { "title": "Après" } }])) })).await;
    let ran = run_now(&state, &id).await;
    assert!(ran["error"].as_str().unwrap().contains("Étape 1 : `launch` se lit seulement dans la dernière étape lancée"), "{ran}");
    assert!(asked.lock().unwrap().is_empty(), "rien après l’étape 1");
    // L’étape d’après est passée, ou le passage s’arrête là : c’est la dernière lancée.
    for (name, list) in [
        ("Passée", json!([{ "function": "outils/cas" }, { "function": "outils/rien", "when": "$prev.why == \"non\"" }])),
        ("Arrêtée", json!([{ "function": "outils/cas", "stopIf": "$prev.why existe" }, { "function": "outils/rien" }])),
    ] {
        let id = create(&state, json!({ "name": name, "trigger": { "kind": "script" }, "action": steps(list) })).await;
        let before = agent_requests(&asked).len();
        assert_eq!(run_now(&state, &id).await["ok"], true, "{name}");
        assert_eq!(agent_requests(&asked).len(), before + 1, "{name}");
    }
    // `ask`, fonction, puis `launch`.
    let id = create(&state, json!({ "name": "Demande", "trigger": { "kind": "script" }, "action": steps(json!([
        { "ask": { "question": "On y va ?", "choices": ["Oui"] } },
        { "function": "outils/echo", "input": { "reponse": "$prev.answer" } },
        { "function": "outils/cas" }
    ])) })).await;
    let before = agent_requests(&asked).len();
    let running = tokio::spawn({
        let (state, id) = (state.clone(), id.clone());
        async move { run_now(&state, &id).await }
    });
    let mut card = None;
    wait_until(|| {
        card = crate::pill::queued_for(&id);
        card.is_some()
    })
    .await;
    let card = card.unwrap();
    crate::pill::handle(&state, "pill.answer", &json!({ "question": card.id, "choice": card.choices[0].id })).await.unwrap().unwrap();
    assert_eq!(running.await.unwrap()["ok"], true);
    assert_eq!(agent_requests(&asked).len(), before + 1);
    // Une capacité en dernier ne lit pas de `launch` : la sortie d’un modèle ne lance rien.
    let id = create(&state, json!({ "name": "Avis", "trigger": { "kind": "script" },
        "action": steps(json!([{ "function": "outils/rien" }, { "capability": "shell.notify", "input": { "title": "Vu" } }])) })).await;
    let before = agent_requests(&asked).len();
    run_now(&state, &id).await;
    assert_eq!(passage_line(&state, &space, &id)["detail"]["agent"], "Aucun agent lancé.");
    assert_eq!(agent_requests(&asked).len(), before);
}

/// La même forme dans les quatre langages : ici une fonction Python, comme en bash plus haut et en script gardé
/// (`agents/tests_scripts_gardes.rs`).
#[tokio::test(flavor = "multi_thread")]
async fn a_python_function_launches_too() {
    let dir = tempfile::tempdir().unwrap();
    let (state, space) = setup(dir.path());
    let asked = simulated_ui(&state);
    let mut manifest = space.module("outils").unwrap();
    manifest.functions.push(crate::space::FunctionDecl { id: "disque".into(), runtime: crate::functions::scripts::Runtime::Python, ..Default::default() });
    space.write_module(&manifest).unwrap();
    let code = "import json\nlibre = 4\nprint(json.dumps({'why': f'{libre} Go libres.', 'launch': {'instruction': 'Range.', 'context': {'libre': libre}}}))\n";
    std::fs::write(space.function_file("outils", "disque"), code).unwrap();
    let id = create(&state, script("Disque", "outils/disque")).await;
    let ran = run_now(&state, &id).await;
    assert_eq!(ran["ok"], true, "{ran}");
    assert_eq!(agent_requests(&asked)[0]["context"], json!({ "libre": 4 }));
    assert_eq!(passage_line(&state, &space, &id)["detail"]["agent"], "Agent lancé (Alfred) : 4 Go libres.");
}

#[tokio::test(flavor = "multi_thread")]
async fn every_trigger_launches() {
    let dir = tempfile::tempdir().unwrap();
    let (state, space) = setup(dir.path());
    let port = serve(&state).await;
    let asked = simulated_ui(&state);
    gives(&space, "cas", &json!({ "why": "Un.", "launch": { "instruction": "Trie." } }));
    let mut manifest = space.module("outils").unwrap();
    manifest.states.push(serde_json::from_value(json!({ "id": "boite", "function": "echo" })).unwrap());
    space.write_module(&manifest).unwrap();
    let action = json!({ "kind": "script", "function": "outils/cas" });
    let make = |name: &str, trigger: Value| create(&state, json!({ "name": name, "trigger": trigger, "action": action.clone() }));
    let webhook = make("Appel", json!({ "kind": "webhook" })).await;
    let cron = make("Heure", json!({ "kind": "cron", "cron": "*/10 * * * *" })).await;
    let watched = make("Boîte", json!({ "kind": "state", "state": "outils/boite" })).await;

    let secret = call(&state, "automations.secret", json!({ "id": webhook })).await.unwrap();
    let sent = reqwest::Client::new()
        .post(format!("http://127.0.0.1:{port}/automations/{webhook}"))
        .header("X-Alfred-Secret", secret["secret"].as_str().unwrap())
        .send()
        .await
        .unwrap();
    assert_eq!(sent.status(), 200);
    assert_eq!(tick(&state, at("2026-12-26 10:10")), vec![cron.clone()]);
    wait_for_run(&state, &space, &cron, 1).await;
    let declared = space.module("outils").unwrap().states[0].clone();
    state_changed(&state, &json!({ "state": "outils/boite", "key": crate::functions::state_targets::params_key(&declared, &Value::Null), "params": {}, "instance": "" }));
    wait_until(|| agent_requests(&asked).len() == 3).await;
    for id in [webhook, cron, watched] {
        wait_until(|| journal(&state, &space).iter().any(|entry| entry["subject"] == json!(id) && entry["detail"]["agent"] == "Agent lancé (Alfred) : Un.")).await;
    }
}

/// L’interface qui ne répond à un agent que lorsqu’on l’arrête.
fn held_agent(state: &Arc<AppState>) -> Arc<AtomicUsize> {
    let asked = Arc::new(AtomicUsize::new(0));
    let mut events = state.events.subscribe();
    tokio::spawn({
        let (state, asked) = (state.clone(), asked.clone());
        async move {
            let mut waiting = None;
            while let Ok(event) = events.recv().await {
                match event.name.as_str() {
                    "automation:agent" => {
                        asked.fetch_add(1, Ordering::SeqCst);
                        waiting = event.payload["requestId"].as_str().map(str::to_string);
                    }
                    "automation:stop" => {
                        if let Some(id) = waiting.take() {
                            let _ = state.resolve_ui(&id, Ok(json!({ "status": "cancelled", "text": "" })));
                        }
                    }
                    _ => {}
                }
            }
        }
    });
    asked
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_cuts_the_script_then_the_agent() {
    let dir = tempfile::tempdir().unwrap();
    let (state, space) = setup(dir.path());
    let asked = held_agent(&state);
    gives(&space, "cas", &json!({ "why": "Un.", "launch": { "instruction": "Trie." } }));
    let slow = space.module_dir("outils").join("functions").join("lent.sh");
    std::fs::write(slow, "cat >/dev/null\nsleep 2\necho '{\"why\":\"Un.\",\"launch\":{\"instruction\":\"Trie.\"}}'\n").unwrap();
    for (function, during_agent) in [("outils/lent", false), ("outils/cas", true)] {
        let id = create(&state, script(function, function)).await;
        let running = tokio::spawn({
            let (state, id) = (state.clone(), id.clone());
            async move { run_now(&state, &id).await }
        });
        if during_agent {
            wait_until(|| asked.load(Ordering::SeqCst) == 1).await;
        } else {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        }
        assert_eq!(call(&state, "automations.stop", json!({ "id": id })).await.unwrap()["stopped"], true);
        let ran = running.await.unwrap();
        assert_eq!((&ran["ok"], &ran["stopped"]), (&json!(true), &json!(true)), "{ran}");
        let said = passage_line(&state, &space, &id)["detail"]["agent"].as_str().unwrap().to_string();
        assert_eq!(said.starts_with("Agent lancé"), during_agent, "{said}");
        assert_eq!(asked.load(Ordering::SeqCst), usize::from(during_agent), "{function}");
    }
}

/// Enregistre une ancienne forme comme la base d’une version d’avant la tient : sans le refus d’aujourd’hui.
fn legacy(state: &AppState, args: Value) -> String {
    let space = state.space().unwrap();
    let mut automation = from_args(&args, None, "agent", &[]).unwrap();
    automation.enabled = true;
    automation.validated = Some(automation.fingerprint(state.port::<dyn crate::agents::api::Runs>().as_ref(), &space));
    let db = lock_db(state).unwrap();
    store(&db, &space.key(), &automation).unwrap();
    automation.id
}

fn old_forms(state: &AppState) -> Vec<String> {
    let step = json!({ "agent": { "id": "courrier", "instruction": "Résume les mails.", "maxMinutes": 5 }, "when": "$prev.total > 0" });
    vec![
        legacy(state, json!({ "id": "action", "name": "Action agent", "trigger": { "kind": "webhook" },
            "action": { "kind": "agent", "instruction": "Relève les mails." } })),
        legacy(state, json!({ "id": "etape", "name": "Une étape", "trigger": { "kind": "cron", "cron": "*/10 * * * *" },
            "action": { "kind": "steps", "steps": [{ "agent": { "instruction": "Trie." } }] } })),
        legacy(state, json!({ "id": "releve", "name": "Relève Gmail et agenda", "trigger": { "kind": "cron", "cron": "*/10 * * * *" },
            "action": { "kind": "steps", "steps": [{ "function": "outils/echo" }, step] },
            "supervision": { "notify": true } })),
    ]
}

#[tokio::test(flavor = "multi_thread")]
async fn old_forms_are_read_stopped_and_said_once() {
    let dir = tempfile::tempdir().unwrap();
    let (state, space) = setup(dir.path());
    let port = serve(&state).await;
    courrier(&state);
    let asked = simulated_ui(&state);
    old_forms(&state);
    let listed = call(&state, "automations.list", Value::Null).await.unwrap();
    let reason = "Elle lance un agent directement. Elle doit passer par un script.";
    for line in listed["automations"].as_array().unwrap() {
        assert_eq!((&line["status"], &line["problem"], &line["stopped"]), (&json!("invalid"), &json!(reason), &json!(true)), "{line}");
        assert!(line["action"].to_string().contains("instruction"), "la consigne reste lisible : {line}");
    }
    let told = agent_list(&state).unwrap();
    for line in told.as_array().unwrap() {
        assert_eq!(line["problem"], reason);
        assert!(line["hint"].as_str().unwrap().contains("return { why:"), "{line}");
    }

    // Aucun déclencheur ni « Lancer » ne les fait partir.
    assert!(tick(&state, at("2026-12-26 10:10")).is_empty());
    assert!(state_watchers(&state).is_empty());
    let secret = call(&state, "automations.secret", json!({ "id": "action" })).await.unwrap();
    let sent = reqwest::Client::new()
        .post(format!("http://127.0.0.1:{port}/automations/action"))
        .header("X-Alfred-Secret", secret["secret"].as_str().unwrap())
        .send()
        .await
        .unwrap();
    assert_eq!(sent.status(), 403);
    for id in ["action", "etape", "releve"] {
        let ran = run_now(&state, id).await;
        assert!(ran["error"].as_str().unwrap().contains("doit passer par un script"), "{ran}");
    }
    assert!(agent_requests(&asked).is_empty());

    // Une notification, une seule, même après deux démarrages.
    let notice = call(&state, "automations.stoppedNotice", Value::Null).await.unwrap();
    assert_eq!(notice["names"], json!(["Action agent", "Relève Gmail et agenda", "Une étape"]), "{notice}");
    assert!(call(&state, "automations.stoppedNotice", Value::Null).await.unwrap().is_null());
    let again = AppState::new(&dir.path().join("data")).unwrap();
    again.set_space(Some(space.clone()));
    assert!(call(&again, "automations.stoppedNotice", Value::Null).await.unwrap().is_null());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conversion_keeps_the_id_the_trigger_the_owner_the_settings_and_the_history() {
    let dir = tempfile::tempdir().unwrap();
    let (state, space) = setup(dir.path());
    courrier(&state);
    let asked = simulated_ui(&state);
    old_forms(&state);
    let _ = run_now(&state, "releve").await;
    let history = journal(&state, &space).iter().filter(|entry| entry["subject"] == "releve").count();
    assert!(history > 0);
    gives(&space, "cas", &json!({ "why": "Un.", "launch": { "agent": "courrier", "instruction": "Résume les mails.", "maxMinutes": 5 } }));
    let converted = save_from(&state, "alfred", &json!({ "id": "releve", "action": { "kind": "script", "function": "outils/cas" } })).unwrap();
    assert_eq!(converted["status"], "active", "{converted}");
    let listed = call(&state, "automations.list", Value::Null).await.unwrap();
    let line = listed["automations"].as_array().unwrap().iter().find(|line| line["id"] == "releve").unwrap();
    assert_eq!(line["name"], "Relève Gmail et agenda");
    assert_eq!(line["trigger"], json!({ "kind": "cron", "cron": "*/10 * * * *" }));
    assert_eq!((&line["owner"], &line["supervision"]["notify"], &line["stopped"]), (&json!("courrier"), &json!(true), &json!(false)), "{line}");
    assert_eq!(journal(&state, &space).iter().filter(|entry| entry["subject"] == "releve").count(), history);
    assert_eq!(run_now(&state, "releve").await["ok"], true);
    assert_eq!(agent_requests(&asked).len(), 1);
}

/// Alfred convertit l’automatisation d’un autre agent avec un script gardé chez lui (`<agent>/scripts/…`). Le `context`,
/// plus long que ce qu’`alfred run` montre (20 000 caractères), arrive entier à l’agent.
#[tokio::test(flavor = "multi_thread")]
async fn alfred_converts_with_the_kept_script_of_another_agent_and_a_long_context_arrives_whole() {
    let dir = tempfile::tempdir().unwrap();
    let (state, _space) = setup(dir.path());
    courrier(&state);
    crate::skills::code_mode::testing::host(&state);
    let asked = simulated_ui(&state);
    old_forms(&state);
    crate::agents::agent_roster::bind(&state, "c-courrier", "courrier").unwrap();
    let code = "return { why: \"Un.\", launch: { agent: \"courrier\", instruction: \"Résume.\", context: { texte: \"é\".repeat(50000) } } };";
    let kept = json!({ "path": "scripts/releve-gmail.ts", "text": code });
    crate::entry::agent_tools::run_tool(&state, "c-courrier", "notebook_write", &kept).await.unwrap();

    let action = json!({ "kind": "script", "function": "courrier/scripts/releve-gmail.ts" });
    let converted = crate::entry::agent_tools::run_tool(&state, "c-alfred", "create_automation", &json!({ "id": "releve", "action": action })).await.unwrap();
    assert_eq!(converted["status"], "active", "{converted}");
    let ran = run_now(&state, "releve").await;
    assert_eq!(ran["ok"], true, "{ran}");
    assert_eq!(agent_requests(&asked)[0]["context"], json!({ "texte": "é".repeat(50_000) }));
    let listed = call(&state, "automations.list", Value::Null).await.unwrap();
    let line = listed["automations"].as_array().unwrap().iter().find(|line| line["id"] == "releve").unwrap();
    assert_eq!(line["owner"], "courrier", "{line}");
}

#[tokio::test(flavor = "multi_thread")]
async fn saving_refuses_a_direct_agent_and_a_model_call_first() {
    let dir = tempfile::tempdir().unwrap();
    let (state, _space) = setup(dir.path());
    let decide = json!({ "capability": "ai.decide", "input": { "text": "$event", "question": "Urgent ?" } });
    for action in [
        json!({ "kind": "agent", "instruction": "Trie." }),
        json!({ "kind": "steps", "steps": [{ "agent": { "instruction": "Trie." } }] }),
        json!({ "kind": "steps", "steps": [{ "function": "outils/echo" }, { "agent": { "instruction": "Trie." } }] }),
        json!({ "kind": "steps", "steps": [decide.clone(), { "function": "outils/echo" }] }),
        json!({ "kind": "steps", "steps": [{ "capability": "ai.oneShot", "input": { "instruction": "x", "schema": {} } }] }),
    ] {
        let args = json!({ "name": "Refusée", "trigger": { "kind": "script" }, "action": action });
        for error in [save_from(&state, "alfred", &args).unwrap_err(), call(&state, "automations.save", args.clone()).await.unwrap_err()] {
            assert!(error.message.contains("return { why: \"Aucun nouveau mail.\" }") && error.message.contains("launch: {"), "{}", error.message);
        }
    }
    // Prévenir ou demander en premier n’appelle aucun modèle ; un modèle après une fonction non plus sans cas.
    for action in [
        json!({ "kind": "steps", "steps": [{ "capability": "shell.notify", "input": { "title": "Bonjour" } }] }),
        json!({ "kind": "steps", "steps": [{ "ask": { "question": "Oui ?", "choices": ["Oui"] } }] }),
        json!({ "kind": "steps", "steps": [{ "function": "outils/echo" }, decide] }),
    ] {
        save_from(&state, "alfred", &json!({ "name": "Gardée", "trigger": { "kind": "script" }, "action": action })).unwrap();
    }
}
