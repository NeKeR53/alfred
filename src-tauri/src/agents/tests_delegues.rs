//! Délégués d’un agent à fiche et d’un passage d’automatisation (AP-22 à AP-26, `docs/agents-et-pastille.md`) :
//! le périmètre de la fiche jusqu’aux règles de chaque harnais, seul Alfred confie à un autre agent, un délégué ne
//! parle à personne, un passage délègue dans ses limites et ses délégués s’arrêtent avec lui.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rusqlite::params;
use serde_json::{json, Value};

use super::claude::{absolute_rule, claude_arguments, claude_options};
use super::codex::{fence_profile, toml_string};
use super::delegation::{self, attach, claim, report, DELEGATE_FORBIDDEN};
use super::opencode::enclosure::folder_rules;
use super::session::{apply_agent_fence, Autonomy, StartOptions};
use crate::agent_skill_fence::AgentFolder;
use crate::clients::testing::test_state;
use crate::state::AppState;

fn text(path: &Path) -> String {
    path.to_string_lossy().to_string()
}

fn skill(root: &Path, name: &str) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("SKILL.md"), format!("---\nname: {name}\ndescription: {name}\n---\n")).unwrap();
    dir
}

/// Coordinatrice dont le harnais est connu, comme pendant son tour.
fn coordinator(state: &AppState, conversation: &str, provider: &str, model: &str) {
    let space = state.space().unwrap();
    delegation::set_coordinator(state, conversation, true, &text(&space.root), "espace-de-travail").unwrap();
    crate::space_db::open(&space)
        .unwrap()
        .execute(
            "UPDATE _alfred_agent_coordinators SET provider = ?2, model = ?3 WHERE conversation = ?1",
            params![conversation, provider, model],
        )
        .unwrap();
}

/// La tâche réclamée pour cette coordinatrice.
fn claimed(state: &AppState, coordinator: &str) -> Vec<Value> {
    claim(state, None, &[], &[]).unwrap().into_iter().filter(|task| task["coordinator"] == coordinator).collect()
}

/// La fiche Veille : le skill « meteo » (pas « secret »), Factures en lecture seule, Rapports en lecture et écriture,
/// la seule capacité Documents, rien sans demander.
fn veille(state: &AppState) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
    let space = state.space().unwrap();
    let meteo = skill(&space.root.join("skills"), "meteo");
    let secret = skill(&space.root.join("skills"), "secret");
    let root = space.root.parent().unwrap().to_path_buf();
    let (factures, rapports) = (root.join("Factures"), root.join("Rapports"));
    std::fs::create_dir_all(&factures).unwrap();
    std::fs::create_dir_all(&rapports).unwrap();
    crate::agent_roster::save_by_user(
        state,
        &json!({
            "id": "veille", "name": "Veille", "mission": "Suit les relances clients.", "skills": ["meteo"],
            "capabilities": ["documents"],
            "folders": [{ "path": factures, "writable": false }, { "path": rapports, "writable": true }],
        }),
    )
    .unwrap();
    let canonical = |path: &PathBuf| crate::folders::plain(&path.canonicalize().unwrap());
    (canonical(&factures), canonical(&rapports), meteo, secret)
}

/// Le délégué d’un agent à fiche est cet agent : ses skills, ses dossiers au même niveau, ses capacités, ses
/// permissions, et le harnais et le modèle de sa coordinatrice, pour Claude, Codex et OpenCode. Il ne choisit ni
/// harnais, ni modèle, ni module.
#[test]
fn a_card_delegate_keeps_the_card_perimeter_on_every_harness() {
    let (state, _dir) = test_state();
    let (factures, rapports, meteo, secret) = veille(&state);
    let (factures_text, rapports_text) = (text(&factures), text(&rapports));
    for (provider, model) in [("claude", "opus"), ("codex", "gpt-5"), ("opencode", "ollama/qwen3")] {
        let (parent, child) = (format!("c-veille-{provider}"), format!("d-veille-{provider}"));
        crate::agent_roster::bind(&state, &parent, "veille").unwrap();
        coordinator(&state, &parent, provider, model);
        delegation::call(&state, &parent, "delegate", &json!({ "tasks": [{ "key": "tri", "goal": "Trier les relances" }] }))
            .unwrap()
            .unwrap();
        let task = claimed(&state, &parent).remove(0);
        assert_eq!(task["agent"], "veille", "{task}");
        assert_eq!((task["provider"].as_str(), task["model"].as_str(), task["inherited"].as_bool()), (Some(provider), Some(model), Some(true)));
        assert_eq!(task["autonomy"], "ask", "fiche sans « Écrire dans son dossier » : le délégué demande aussi");
        attach(&state, task["id"].as_str().unwrap(), &child).unwrap();
        assert_eq!(crate::agent_roster::agent_of(&state, &child), "veille", "le cœur rattache le délégué à la fiche");

        let space = state.space().unwrap();
        let mut options = StartOptions { cwd: text(&space.root), conversation: Some(child.clone()), autonomy: Autonomy::Workspace, ..StartOptions::default() };
        apply_agent_fence(&state, &mut options);
        let mut folders = options.agent_folders.clone();
        folders.sort();
        assert_eq!(folders, vec![AgentFolder { path: factures.clone(), writable: false }, AgentFolder { path: rapports.clone(), writable: true }]);
        assert!(options.skill_dirs.contains(&text(&meteo)), "{:?}", options.skill_dirs);
        assert!(options.denied_dirs.contains(&text(&secret)), "{:?}", options.denied_dirs);
        match provider {
            "claude" => {
                let args = claude_arguments(&claude_options(&options, Vec::new()), Some(4242), None).unwrap();
                let flags = |flag: &str| -> Vec<String> { args.windows(2).filter(|pair| pair[0] == flag).map(|pair| pair[1].clone()).collect() };
                assert!(flags("--disallowedTools").contains(&format!("Edit({})", absolute_rule(&factures_text))), "{args:?}");
                assert!(flags("--allowedTools").contains(&format!("Edit({})", absolute_rule(&rapports_text))), "{args:?}");
            }
            "codex" => {
                let profile = fence_profile(&options, false).expect("profil des dossiers").join(" ");
                assert!(profile.contains(&format!("{}=\"read\"", toml_string(&factures_text))), "{profile}");
                assert!(profile.contains(&format!("{}=\"write\"", toml_string(&rapports_text))), "{profile}");
            }
            _ => {
                let rules = folder_rules(&options.agent_folders, Path::new(&options.cwd));
                let has = |path: &str, effect: &str| {
                    rules.iter().any(|rule| rule["action"] == "edit" && rule["resource"].as_str().is_some_and(|r| r.starts_with(path)) && rule["effect"] == effect)
                };
                assert!(has(&factures_text, "deny") && has(&rapports_text, "allow"), "{rules:?}");
            }
        }
        // Capacités et permissions de la fiche : Documents seulement, écriture chez un service sur accord (AP-5).
        assert!(crate::agent_capabilities::refuses(&state, &child, "meeting_start").is_some());
        assert!(crate::agent_capabilities::refuses(&state, &child, "read_document").is_none());
        assert_eq!(crate::agent_roster::outside_permission(&state, &child), Some(crate::agent_roster::Outside::Asks));
        assert!(!crate::agent_roster::listens_freely(&state, &child));
        // Sa charte : un délégué de Veille, qui ne parle à personne.
        let charter = crate::agent_roster::bind(&state, &child, "veille").unwrap()["instructions"].as_str().unwrap().to_string();
        assert!(charter.contains("Tu es un délégué de Veille") && charter.contains("meteo"), "{charter}");
        assert!(!charter.contains("ask_agent --agent") && !charter.contains("request_mission --agent"), "{charter}");
    }
    // Ni harnais, ni modèle, ni module choisis par la tâche.
    for (field, value) in [("provider", "claude"), ("model", "sonnet"), ("module", "notes")] {
        let mut task = json!({ "key": "x", "goal": "y" });
        task[field] = json!(value);
        let refused = delegation::call(&state, "c-veille-claude", "delegate", &json!({ "tasks": [task] })).unwrap().unwrap_err();
        assert!(refused.message.contains("Retire"), "{field} : {}", refused.message);
    }
    // La charte dit que ses workers sont des sous-agents de son harnais (AP-87), qui ne parlent à aucun agent.
    let charter = crate::agent_roster::bind(&state, "c-veille-claude", "veille").unwrap()["instructions"].as_str().unwrap().to_string();
    assert!(charter.contains("lance des sous-agents de ton harnais") && charter.contains("`ask_agent`, `tell_agent`"), "{charter}");
}

/// L’autonomie du délégué ne dépasse jamais celle de sa coordinatrice : celle de sa session, sinon celle
/// de sa conversation, sinon le mode par défaut.
#[test]
fn a_card_delegate_is_never_more_autonomous_than_its_coordinator() {
    let (state, _dir) = test_state();
    crate::agent_roster::save_by_user(&state, &json!({ "id": "compta", "name": "Compta", "mission": "Range les factures.", "withoutAsking": ["espace"] })).unwrap();
    for conversation in ["c-compta", "c-compta-stricte"] {
        crate::agent_roster::bind(&state, conversation, "compta").unwrap();
        coordinator(&state, conversation, "claude", "opus");
    }
    crate::consents::TEST_AUTONOMY.lock().unwrap().push(("c-compta-stricte", Autonomy::Strict));
    let one = json!({ "tasks": [{ "key": "a", "goal": "Ranger" }] });
    delegation::call(&state, "c-compta", "delegate", &one).unwrap().unwrap();
    delegation::call(&state, "c-compta-stricte", "delegate", &one).unwrap().unwrap();
    let all = claim(&state, None, &[], &[]).unwrap();
    let autonomy = |coordinator: &str| all.iter().find(|task| task["coordinator"] == coordinator).unwrap()["autonomy"].clone();
    assert_eq!(autonomy("c-compta"), "ask", "le mode d’Alfred : la fiche n’enlève rien (AP-68)");
    assert_eq!(autonomy("c-compta-stricte"), "strict", "« Accord à chaque action » : le délégué aussi");
    crate::consents::TEST_AUTONOMY.lock().unwrap().retain(|(conversation, _)| *conversation != "c-compta-stricte");
    // Une fiche qui ne peut plus travailler : son délégué ne part pas, plutôt que de partir sans elle.
    delegation::call(&state, "c-compta", "delegate", &json!({ "tasks": [{ "key": "b", "goal": "Ranger encore" }] })).unwrap().unwrap();
    crate::agent_roster::remove(&state, "compta").unwrap();
    assert!(claim(&state, None, &[], &[]).unwrap().iter().all(|task| task["launch"] == "report"), "aucun délégué ne part");
}

/// Une coordinatrice sur un modèle secret ne confie rien à un modèle public ; sans harnais précisé, son délégué
/// prend le sien.
#[test]
fn a_coordinator_on_a_secret_model_keeps_its_delegates_secret() {
    let (state, _dir) = test_state();
    crate::app_db::set_setting(
        &state.app_db.lock().unwrap(),
        "ai.secret.models",
        &json!({ "harness": [{ "provider": "opencode", "model": "ollama/qwen3" }] }),
    )
    .unwrap();
    coordinator(&state, "c-secret", "opencode", "ollama/qwen3");
    let public = json!({ "tasks": [{ "key": "a", "goal": "x", "provider": "claude", "model": "opus" }] });
    let refused = delegation::call(&state, "c-secret", "delegate", &public).unwrap().unwrap_err();
    assert!(refused.message.contains("modèle secret") && refused.message.contains("Claude Code · opus"), "{}", refused.message);
    delegation::call(&state, "c-secret", "delegate", &json!({ "tasks": [{ "key": "b", "goal": "x" }] })).unwrap().unwrap();
    let task = claimed(&state, "c-secret").remove(0);
    assert_eq!((task["provider"].as_str(), task["model"].as_str()), (Some("opencode"), Some("ollama/qwen3")));
}

/// Seul Alfred confie une tâche à un autre agent ; un agent à fiche est renvoyé vers `request_mission`. Le compte
/// rendu d’une mission laisse une trace dans le fil d’Alfred, pas celui du délégué d’un agent à fiche.
#[test]
fn only_alfred_entrusts_a_task_to_another_agent() {
    let (state, _dir) = test_state();
    for (id, name) in [("mails", "Mails"), ("jira", "Jira")] {
        crate::agent_roster::save_by_user(&state, &json!({ "id": id, "name": name, "mission": format!("Gère {name}.") })).unwrap();
    }
    crate::agent_roster::bind(&state, "c-mails", "mails").unwrap();
    for agent in ["jira", "alfred"] {
        let other = json!({ "tasks": [{ "key": "ticket", "goal": "Ouvre un ticket", "agent": agent }] });
        let refused = delegation::call(&state, "c-mails", "delegate", &other).unwrap().unwrap_err();
        assert!(refused.message.contains("request_mission") && refused.message.contains(agent), "{}", refused.message);
    }
    let own = json!({ "tasks": [{ "key": "tri", "goal": "Trie", "agent": "mails" }] });
    // Son worker est un sous-agent natif (AP-87) ; seule une conversation marquée « Répartir le travail » délègue encore.
    let refused = delegation::call(&state, "c-mails", "delegate", &own).unwrap().unwrap_err().message;
    assert!(refused.contains("sous-agent de ton harnais"), "{refused}");
    delegation::set_coordinator(&state, "c-mails", true, &state.space().unwrap().root.to_string_lossy(), "espace-de-travail").unwrap();
    delegation::call(&state, "c-mails", "delegate", &own).unwrap().unwrap();
    let entrusted = json!({ "tasks": [{ "key": "ticket", "goal": "Ouvre un ticket", "agent": "jira" }] });
    delegation::call(&state, "c-alfred", "delegate", &entrusted).unwrap().unwrap();
    let all = claim(&state, None, &[], &[]).unwrap();
    let mails = all.iter().find(|task| task["coordinator"] == "c-mails").unwrap().clone();
    let alfred = all.iter().find(|task| task["coordinator"] == "c-alfred").unwrap().clone();
    assert_eq!((mails["agent"].as_str(), alfred["agent"].as_str()), (Some("mails"), Some("jira")));
    // Une conversation de page ne confie pas non plus à un agent.
    let page = crate::app_db::AgentScope { module: "notes".into(), ..Default::default() };
    crate::app_db::set_agent_scope(&state.app_db.lock().unwrap(), "page", &page).unwrap();
    delegation::set_coordinator(&state, "page", true, &text(&state.space().unwrap().root), "espace-de-travail").unwrap();
    let refused = delegation::delegate(&state, "page", &entrusted).unwrap_err();
    assert!(refused.message.contains("retire `agent`"), "{}", refused.message);

    let traces = || crate::agent_traces::list(&state, 100).unwrap().len();
    let before = traces();
    report(&state, mails["id"].as_str().unwrap(), &json!({ "status": "success", "summary": "Trié." }), "").unwrap();
    assert_eq!(traces(), before, "le délégué de Mails ne laisse pas de compte rendu de mission");
    report(&state, alfred["id"].as_str().unwrap(), &json!({ "status": "success", "summary": "Ticket ouvert." }), "").unwrap();
    assert_eq!(traces(), before + 1, "la mission confiée par Alfred en laisse un");
}

/// Un délégué, d’Alfred comme d’un agent à fiche, ne délègue pas et n’a pas de fil à lui : ces outils lui sont refusés à
/// l’appel et absents de sa liste. Le reste lui est ouvert, comme à sa coordinatrice (garde-fous retirés le 2026-12-22).
#[tokio::test(flavor = "multi_thread")]
async fn a_delegate_has_the_tools_of_its_coordinator_but_no_thread_of_its_own() {
    let (state, _dir) = test_state();
    crate::agent_roster::save_by_user(&state, &json!({ "id": "mails", "name": "Mails", "mission": "Gère les mails." })).unwrap();
    crate::agent_roster::save_by_user(&state, &json!({ "id": "jira", "name": "Jira", "mission": "Gère Jira." })).unwrap();
    crate::agent_roster::bind(&state, "c-mails", "mails").unwrap();
    let one = json!({ "tasks": [{ "key": "a", "goal": "x" }] });
    for (parent, child) in [("c-alfred", "d-alfred"), ("c-mails", "d-mails")] {
        delegation::set_coordinator(&state, parent, true, &state.space().unwrap().root.to_string_lossy(), "espace-de-travail").unwrap();
        delegation::call(&state, parent, "delegate", &one).unwrap().unwrap();
        attach(&state, claimed(&state, parent)[0]["id"].as_str().unwrap(), child).unwrap();
        let args = json!({ "agent": "jira", "request": "x", "decision": "confier", "tasks": [{ "key": "b", "goal": "y" }] });
        for name in DELEGATE_FORBIDDEN {
            let refused = crate::agent_tools::call_tool(&state, child, name, &args).await.unwrap_err();
            assert!(refused.message.contains("délégué"), "{child} · {name} : {}", refused.message);
        }
        let listed: Vec<String> =
            crate::agent_tools::tools(&state, child).iter().filter_map(|tool| tool["name"].as_str().map(str::to_string)).collect();
        assert!(DELEGATE_FORBIDDEN.iter().all(|name| !listed.iter().any(|tool| tool == name)), "{child} : {listed:?}");
        for open in ["memory_note", "notebook_write", "create_automation"] {
            assert!(listed.iter().any(|tool| tool == open), "{child} · {open} : {listed:?}");
        }
        let noted = crate::agent_tools::call_tool(&state, child, "notebook_write", &json!({ "path": "suivi.md", "text": "Vu." })).await;
        assert!(noted.is_ok(), "{child} : {noted:?}");
    }
}

/// Un passage d’automatisation délègue : 5 tâches au plus, dans son périmètre (ni agent, ni harnais, ni mode
/// complet). Ses délégués gardent les limites du passage ; il les attend dans son tour, sans être relancé, et ceux
/// qui travaillent encore s’arrêtent avec lui. Le passage suivant a de nouveau ses 5 tâches.
#[tokio::test(flavor = "multi_thread")]
async fn an_automation_run_delegates_within_its_limits() {
    let (state, _dir) = test_state();
    let scope = crate::app_db::AgentScope { module: "automatisation:tri".into(), ..Default::default() };
    crate::app_db::set_agent_scope(&state.app_db.lock().unwrap(), "auto-tri", &scope).unwrap();
    assert!(delegation::may_delegate(&state, "auto-tri"));
    let listed = crate::agent_tools::tools(&state, "auto-tri");
    assert!(listed.iter().any(|tool| tool["name"] == "delegate") && listed.iter().any(|tool| tool["name"] == "task_status"));
    let tasks = |keys: &[&str]| json!({ "tasks": keys.iter().map(|key| json!({ "key": key, "goal": format!("Trier {key}") })).collect::<Vec<_>>() });
    for (bad, expected) in [
        (json!({ "key": "a", "goal": "x", "agent": "mails" }), "retire `agent`"),
        (json!({ "key": "a", "goal": "x", "provider": "claude" }), "Retire"),
        (json!({ "key": "a", "goal": "x", "mode": "complet" }), "mode complet"),
    ] {
        let refused = crate::agent_tools::call_tool(&state, "auto-tri", "delegate", &json!({ "tasks": [bad] })).await.unwrap_err();
        assert!(refused.message.contains(expected), "{}", refused.message);
    }
    let six = crate::agent_tools::call_tool(&state, "auto-tri", "delegate", &tasks(&["1", "2", "3", "4", "5", "6"])).await.unwrap_err();
    assert!(six.message.contains("5 tâches au plus (déjà 0)"), "{}", six.message);
    let first = crate::agent_tools::call_tool(&state, "auto-tri", "delegate", &tasks(&["a", "b", "c"])).await.unwrap();
    assert!(first["next"].as_str().unwrap().contains("task_status --wait"), "{first}");
    let more = crate::agent_tools::call_tool(&state, "auto-tri", "delegate", &tasks(&["d", "e", "f"])).await.unwrap_err();
    assert!(more.message.contains("(déjà 3)"), "{}", more.message);
    crate::agent_tools::call_tool(&state, "auto-tri", "delegate", &tasks(&["d", "e"])).await.unwrap();

    let ready = claimed(&state, "auto-tri");
    assert_eq!(ready.len(), 5);
    assert!(ready.iter().all(|task| task["autonomy"] == "ask"), "le mode du passage (AP-68)");
    for (i, task) in ready.iter().enumerate() {
        attach(&state, task["id"].as_str().unwrap(), &format!("d-tri-{i}")).unwrap();
    }
    // Le délégué garde le passage, avec les outils de son agent (garde-fou retiré le 2026-12-22), mais ne délègue pas.
    assert_eq!(crate::agent_tools::scope_of(&state, "d-tri-0").unwrap().module, "automatisation:tri");
    let names: Vec<String> =
        crate::agent_tools::tools(&state, "d-tri-0").iter().filter_map(|tool| tool["name"].as_str().map(str::to_string)).collect();
    assert!(!names.iter().any(|name| name == "delegate"), "{names:?}");
    assert!(["create_automation", "memory_note"].iter().all(|open| names.iter().any(|name| name == open)), "{names:?}");
    // Un rapport ne relance pas le passage : il attend ses délégués dans son tour.
    for task in &ready[..4] {
        let reported = report(&state, task["id"].as_str().unwrap(), &json!({ "status": "success", "summary": "Trié." }), "").unwrap();
        assert!(reported.get("message").is_none(), "{reported}");
    }
    let started = Instant::now();
    let status = crate::agent_tools::call_tool(&state, "auto-tri", "task_status", &json!({ "wait": 1 })).await.unwrap();
    assert!(started.elapsed() >= Duration::from_millis(900) && started.elapsed() < Duration::from_secs(5));
    assert_eq!(status.as_array().unwrap().iter().filter(|task| task["status"] == "running").count(), 1);
    let last = ready[4]["id"].as_str().unwrap().to_string();
    let waiting = tokio::spawn({
        let state = state.clone();
        async move { crate::agent_tools::call_tool(&state, "auto-tri", "task_status", &json!({ "wait": 30 })).await.unwrap() }
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    report(&state, &last, &json!({ "status": "success", "summary": "Trié." }), "").unwrap();
    let done = tokio::time::timeout(Duration::from_secs(5), waiting).await.expect("l’attente rend la main à la fin des tâches").unwrap();
    assert!(done.as_array().unwrap().iter().all(|task| task["status"] == "success"), "{done}");

    // Fin du passage : le compteur repart, et un délégué qui travaille encore s’arrête avec le passage suivant.
    assert_eq!(delegation::passage_ended(&state, "auto-tri"), 0);
    crate::agent_tools::call_tool(&state, "auto-tri", "delegate", &tasks(&["1", "2", "3", "4", "5"])).await.unwrap();
    let again = claimed(&state, "auto-tri");
    attach(&state, again[0]["id"].as_str().unwrap(), "d-tri-again").unwrap();
    assert_eq!(delegation::passage_ended(&state, "auto-tri"), 5);
    let stopped = claim(&state, None, &[], &[]).unwrap();
    assert!(stopped.iter().any(|task| task["launch"] == "stop" && task["conversation"] == "d-tri-again"), "{stopped:?}");
    let status = delegation::call(&state, "auto-tri", "task_status", &json!({})).unwrap().unwrap();
    let ended: Vec<&Value> = status.as_array().unwrap().iter().filter(|task| task["summary"] == "Arrêtée à la fin du passage de l’automatisation.").collect();
    assert_eq!(ended.len(), 5, "{status}");
    assert!(ended.iter().all(|task| task["status"] == "cancelled"));
}

/// Bout à bout : un passage dont l’agent délègue puis dépasse sa durée maximale (la coquille rend « timeout ») échoue,
/// et ses délégués s’arrêtent avec lui.
#[tokio::test(flavor = "multi_thread")]
async fn the_delegates_of_a_run_stop_when_it_reaches_its_maximum_duration() {
    let (state, _dir) = test_state();
    let mut events = state.events.subscribe();
    let seen = Arc::new(std::sync::Mutex::new(None::<String>));
    tokio::spawn({
        let (state, seen) = (state.clone(), seen.clone());
        async move {
            while let Ok(event) = events.recv().await {
                if event.name != "automation:agent" {
                    continue;
                }
                let conversation = event.payload["conversation"].as_str().unwrap().to_string();
                let batch = json!({ "tasks": [{ "key": "a", "goal": "Lire" }, { "key": "b", "goal": "Classer" }] });
                crate::agent_tools::call_tool(&state, &conversation, "delegate", &batch).await.unwrap();
                for (i, task) in claim(&state, None, &[], &[]).unwrap().iter().enumerate() {
                    attach(&state, task["id"].as_str().unwrap(), &format!("d-run-{i}")).unwrap();
                }
                *seen.lock().unwrap() = Some(conversation);
                let id = event.payload["requestId"].as_str().unwrap().to_string();
                let _ = state.resolve_ui(&id, Ok(json!({ "status": "timeout" })));
            }
        }
    });
    let invoke = |command: &'static str, args: Value| {
        let state = state.clone();
        async move { crate::automations::handle(&state, command, &args).await.unwrap() }
    };
    let created = invoke("automations.save", json!({
        "name": "Tri", "trigger": { "kind": "script" }, "action": { "kind": "agent", "instruction": "Trie les mails.", "maxMinutes": 1 },
    }))
    .await
    .unwrap();
    let run = invoke("automations.runNow", json!({ "id": created["id"] })).await.unwrap();
    assert_eq!(run["ok"], false, "{run}");
    assert!(run["error"].as_str().unwrap().contains("dépassé 1 minutes"), "{run}");
    let conversation = seen.lock().unwrap().clone().expect("l’agent du passage a délégué");
    let status = delegation::call(&state, &conversation, "task_status", &json!({})).unwrap().unwrap();
    let tasks = status.as_array().unwrap();
    assert_eq!(tasks.len(), 2, "{status}");
    assert!(tasks.iter().all(|task| task["status"] == "cancelled" && task["summary"] == "Arrêtée à la fin du passage de l’automatisation."), "{status}");
    let stops = claim(&state, None, &[], &[]).unwrap();
    assert_eq!(stops.iter().filter(|task| task["launch"] == "stop").count(), 2, "la coquille arrête les deux délégués : {stops:?}");
}

/// AP-46 : une mission d’Alfred se mène dans le fil unique de l’agent. Le fil garde ses droits, ne s’archive pas, et
/// une interruption de session ne coupe pas la mission que l’interface suit.
#[tokio::test(flavor = "multi_thread")]
async fn a_mission_runs_in_the_single_thread_of_its_agent() {
    let (state, _dir) = test_state();
    veille(&state);
    let command = |name: &'static str, args: Value| {
        let state = state.clone();
        async move { delegation::handle(&state, name, &args).await.unwrap() }
    };
    let send = |mission: &str| {
        crate::agent_roster::send_to_agent(&state, "fil-alfred", &json!({ "agent": "veille", "mission": mission, "key": mission })).unwrap()
    };
    let status = |id: &str| -> String {
        crate::space_db::open(&state.space().unwrap())
            .unwrap()
            .query_row("SELECT status FROM _alfred_agent_tasks WHERE id = ?1", [id], |row| row.get(0))
            .unwrap()
    };

    send("Relances");
    let task = claimed(&state, "fil-alfred").remove(0);
    let id = task["id"].as_str().unwrap().to_string();
    assert_eq!((&task["thread"], &task["agentName"], &task["launch"]), (&json!(true), &json!("Veille"), &json!("start")), "{task}");
    assert!(task["rules"].as_str().unwrap().contains("dans ton fil"), "{task}");
    // Le départ se lit dans le fil d’Alfred.
    let traces = crate::agent_traces::list(&state, 10).unwrap();
    assert_eq!((&traces[0]["kind"], &traces[0]["toName"]), (&json!("mission"), &json!("Veille")), "{traces:?}");

    command("agents.tasks.attach", json!({ "id": id, "conversation": "fil-veille", "thread": true, "provider": "codex" })).await.unwrap();
    // Le fil reste celui de l’agent : il parle, demande, tient son carnet.
    assert!(!delegation::is_delegate_conversation(&state, "fil-veille") && !delegation::runs_for_another(&state, "fil-veille"));
    assert_eq!(crate::agent_roster::agent_of(&state, "fil-veille"), "veille");
    assert_eq!(delegation::coordinator_of(&state, "fil-veille").as_deref(), Some("fil-alfred"));

    // Le fil change de session derrière la mission : l’interface la suit, elle continue.
    delegation::session_closed(&state, "fil-veille");
    assert_eq!(status(&id), "interrupted");
    assert!(claim(&state, None, std::slice::from_ref(&id), &[]).unwrap().is_empty());
    assert_eq!(status(&id), "running");

    // Finie, elle ne tient plus le fil ; une relance y revient.
    report(&state, &id, &json!({ "status": "success", "summary": "Fait." }), "Fait.").unwrap();
    assert_eq!(delegation::coordinator_of(&state, "fil-veille"), None);
    delegation::relaunch(&state, "fil-alfred", &id, Some("Encore Durand."), false).unwrap();
    let again = claimed(&state, "fil-alfred").remove(0);
    assert_eq!((&again["launch"], &again["thread"], &again["conversation"]), (&json!("continue"), &json!(true), &json!("fil-veille")));

    // Arrêter Alfred arrête la mission seule : le fil n’est ni rendu à interrompre en entier, ni archivé.
    assert!(delegation::stop(&state, "fil-alfred").unwrap().running.is_empty());
    let stop = claim(&state, None, &[], &[]).unwrap();
    assert_eq!((&stop[0]["launch"], &stop[0]["thread"]), (&json!("stop"), &json!(true)), "{stop:?}");
    delegation::archive_task(&state, "fil-alfred", &id).unwrap();
    assert!(claim(&state, None, &[], &[]).unwrap().is_empty(), "aucun archivage du fil");

    // Un worker n’a plus de conversation : c’est un sous-agent natif (AP-87).
    assert!(crate::agent_roster::send_to_agent(&state, "fil-alfred", &json!({ "mission": "Lis les mails." })).is_err());
}

/// Arrêter Alfred arrête toute la chaîne (AP-80) : la mission, les délégués que l’agent a lancés pour elle, même quand
/// elle a déjà rendu son compte rendu, et leurs suites. Ce que l’utilisateur a demandé lui-même à l’agent continue.
#[tokio::test]
async fn stopping_alfred_stops_the_whole_chain_and_nothing_else() {
    let (state, _dir) = test_state();
    veille(&state);
    let sql = |query: &str| crate::space_db::open(&state.space().unwrap()).unwrap().execute(query, []).unwrap();
    crate::agent_roster::send_to_agent(&state, "fil-alfred", &json!({ "agent": "veille", "mission": "Relances", "key": "relances" })).unwrap();
    let mission = claimed(&state, "fil-alfred").remove(0)["id"].as_str().unwrap().to_string();
    delegation::handle(&state, "agents.tasks.attach", &json!({ "id": mission, "conversation": "fil-veille", "thread": true, "provider": "codex" }))
        .await
        .unwrap()
        .unwrap();
    // La mission a rendu compte, un de ses délégués travaille encore ; sa suite et la demande de l’utilisateur aussi.
    let task = |id: &str, asked_in: &str| {
        sql(&format!(
            "INSERT INTO _alfred_agent_tasks (id, coordinator, key, goal, cwd, mode, depends, status, conversation, position, created_at, updated_at, asked_in)
             VALUES ('{id}', 'fil-veille', '{id}', 'x', '', 'espace-de-travail', '[]', 'running', 'conv-{id}', 0, 0, 0, '{asked_in}')"
        ))
    };
    task("premier", &format!("mission-{mission}:1"));
    task("suite", "task:premier:2");
    task("direct", "message-de-l-utilisateur");
    report(&state, &mission, &json!({ "status": "partial", "summary": "En cours." }), "En cours.").unwrap();

    let stopped = delegation::stop(&state, "fil-alfred").unwrap();
    let mut running = stopped.running.clone();
    running.sort();
    assert_eq!(running, ["conv-premier", "conv-suite"]);
    assert!(stopped.turns.iter().any(|turn| turn.conversation == "fil-veille" && turn.turn == format!("mission-{mission}:")));
    assert!(stopped.turns.iter().any(|turn| turn.conversation == "fil-veille" && turn.turn == "task:suite:"));
    assert!(!stopped.tasks.contains(&"direct".to_string()));
    // Un compte rendu arrivé après l’arrêt ne relance personne.
    let late = report(&state, "premier", &json!({ "status": "success", "summary": "Fini." }), "Fini.").unwrap();
    assert_eq!((&late["ignored"], &late["message"]), (&json!(true), &Value::Null), "{late}");
    // L’arrêt de l’agent, lui, arrête aussi ce que l’utilisateur lui a demandé.
    assert_eq!(delegation::stop(&state, "fil-veille").unwrap().running, ["conv-direct"]);
}
