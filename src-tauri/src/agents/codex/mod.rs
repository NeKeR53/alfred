//! Codex : `codex app-server`, JSON-RPC ligne à ligne, sur les types générés depuis
//! `codex app-server generate-json-schema` (`generated.rs`, voir `src-tauri/codegen`). Les paramètres envoyés sont
//! construits puis validés par ces types ; les notifications sont lues par eux. Un message que les types ne
//! reconnaissent pas (CLI plus récent) est ignoré sans faire échouer la session.

mod approvals;
mod background;
mod config;
mod conversation;
mod driver;
mod events;
#[rustfmt::skip]
#[allow(clippy::all)]
mod generated;
mod protocol;
mod rpc;
mod shared;
mod state;
mod translation;
mod utility;

#[cfg(test)]
pub(super) use config::policy;
#[cfg(test)]
pub(in crate::agents) use config::{fence_profile, toml_string};
pub(super) use driver::{shutdown, Codex};
pub use utility::{logged_in, models, servers, skills_command};
#[cfg(test)]
pub(super) use utility::account_logged_in;

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use serde_json::{json, Value};

    use super::background::{keep_result, note_read, track_child};
    use super::config::{fence_profile, heredoc_prefix, imposed, page_policy, policy, process_config, session_config, toml_string, windows_sandbox};
    use super::generated as g;
    use super::protocol::{read, typed};
    use super::state::State;
    use super::translation::{activity_from_item, error_notice, input, last_usage, plan_from_update, track_tasks, turn_end};
    use crate::agents::event::{ActivityKind, ActivityStatus, AgentTask, HarnessEvent, PlanStatus, PlanStep, TaskKind, TaskStatus};
    use crate::agents::session::{Autonomy, InputFile, StartOptions};

    /// Page bâtie sur un skill : Codex ne lit aucun AGENTS.md ; une autre conversation garde le sien.
    #[test]
    fn a_skill_page_reads_no_agents_md() {
        let page = StartOptions { without_space_guide: true, ..StartOptions::default() };
        assert_eq!(session_config(&page, &[])["project_doc_max_bytes"], 0);
        assert_eq!(session_config(&StartOptions::default(), &[]), json!({}));
    }

    /// Le processus sert plusieurs conversations : le jeton de la CLI `alfred` va dans la configuration du fil.
    #[test]
    fn the_alfred_token_goes_in_the_thread_config() {
        let env = [("ALFRED_SDK_TOKEN", "jeton".to_string()), ("PATH", "/alfred:/usr/bin".to_string())];
        let config = session_config(&StartOptions::default(), &env);
        assert_eq!(config, json!({ "shell_environment_policy.set.ALFRED_SDK_TOKEN": "jeton" }));
        let one_shot = session_config(&StartOptions { one_shot: true, ..StartOptions::default() }, &env);
        assert_eq!(one_shot["features.shell_tool"], false);
        assert_eq!(one_shot["shell_environment_policy.set.ALFRED_SDK_TOKEN"], "jeton");
    }

    /// Bac à sable sans `/tmp` : le fichier temporaire d’un `<<'EOF'` de zsh va dans un dossier où l’agent écrit.
    #[test]
    fn a_heredoc_of_zsh_stays_in_a_writable_folder() {
        let options = |autonomy, work_dirs: &[&str]| StartOptions { autonomy, cwd: "/espace".into(), work_dirs: work_dirs.iter().map(|dir| dir.to_string()).collect(), ..StartOptions::default() };
        // Comparés comme des chemins : lancé sous Windows, l’essai y lit `\` à la place de `/`.
        let prefix = |options: &StartOptions| heredoc_prefix(options, false).map(std::path::PathBuf::from);
        assert_eq!(prefix(&options(Autonomy::Workspace, &[])), Some("/espace/.zsh".into()));
        assert_eq!(prefix(&options(Autonomy::Strict, &["/rapports"])), Some("/rapports/.zsh".into()));
        for (free, windows) in [(options(Autonomy::Ask, &[]), false), (options(Autonomy::Auto, &[]), false), (options(Autonomy::Workspace, &[]), true)] {
            assert_eq!(heredoc_prefix(&free, windows), None);
        }
    }

    /// Page en « Accord à chaque action » avec un dossier accordé : écriture sans demande dans ce dossier seul.
    #[test]
    fn a_page_writes_in_its_folders_only() {
        let page = StartOptions {
            autonomy: Autonomy::Strict,
            cwd: "/espace/modules/rapports".into(),
            work_dirs: vec!["/Users/a/Rapports".into()],
            ..StartOptions::default()
        };
        let (approval, sandbox, turn) = page_policy(&page, false).unwrap();
        assert_eq!((approval, sandbox), (json!("on-request"), json!("workspace-write")));
        assert_eq!(turn["writableRoots"], json!(["/Users/a/Rapports"]));
        assert!(page_policy(&page, true).is_none());
        assert!(page_policy(&StartOptions { work_dirs: Vec::new(), ..page.clone() }, false).is_none());
        assert!(page_policy(&StartOptions { autonomy: Autonomy::Auto, ..page }, false).is_none());
    }

    /// Agent à fiche avec un seul skill coché : Codex n’a que lui, et son script passe sans demande. L’autre skill de
    /// l’espace et les skills personnels sont désactivés par sa configuration (AP-102) ; leurs fichiers ne sont pas fermés.
    #[test]
    fn an_agent_with_one_checked_skill_sees_only_that_one() {
        let dir = tempfile::tempdir().unwrap();
        let space = crate::kernel::space::Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        for name in ["meteo", "secret"] {
            let skill = space.root.join("skills").join(name);
            std::fs::create_dir_all(skill.join("scripts")).unwrap();
            std::fs::write(skill.join("SKILL.md"), format!("---\nname: {name}\n---\n")).unwrap();
            std::fs::write(skill.join("scripts/run.py"), "print(1)\n").unwrap();
        }
        let home = dir.path().join("home");
        std::fs::create_dir_all(home.join(".agents/skills/perso")).unwrap();
        let fence = crate::agents::agent_skill_fence::fence_of(crate::agents::test_skills::<dyn crate::skills::api::SkillCatalog>().as_ref(), &space, &["meteo".into()], &Some(home.clone()));
        let text = |dirs: &[std::path::PathBuf]| dirs.iter().map(|dir| dir.to_string_lossy().to_string()).collect::<Vec<_>>();
        let cwd = space.root.to_string_lossy().to_string();
        let options = StartOptions {
            cwd: cwd.clone(),
            autonomy: Autonomy::Workspace,
            given_skills_only: true,
            given_skills: text(&fence.given),
            closed_dirs: text(&fence.closed),
            skill_dirs: text(&fence.allowed),
            skill_scripts: fence.scripts.clone(),
            ..StartOptions::default()
        };
        let config = process_config(&options).join(" ");
        assert!(!config.contains("skills.include_instructions"), "le skill coché est montré : {config}");
        // `skills/` de l’espace n’est pas un dossier que Codex cherche : l’autre skill n’y est donc jamais nommé.
        assert!(!config.contains("secret"), "{config}");
        let last = config.rsplit("{path=").next().unwrap();
        assert!(last.contains("meteo") && last.contains("enabled=true"), "{config}");
        let secret = space.root.join("skills").join("secret").to_string_lossy().to_string();
        assert!(!config.contains("permissions."), "aucun fichier fermé : {config}");
        let script = space.root.join("skills").join("meteo").join("scripts").join("run.py");
        assert!(crate::agents::test_skills::<dyn crate::skills::api::SkillCommands>().is_granted_command(&format!("python3 {}", script.display()), &options.granted(), &space.root));
        assert!(!crate::agents::test_skills::<dyn crate::skills::api::SkillCommands>().is_granted_command(&format!("python3 {secret}/scripts/run.py"), &options.granted(), &space.root));
        // Un dossier accordé en lecture seule le reste : le profil de permissions le tient, sauf en accès complet.
        let folder = crate::agents::agent_skill_fence::AgentFolder { path: "/contrats".into(), writable: false };
        let options = StartOptions { agent_folders: vec![folder], ..options };
        let profile = fence_profile(&options, false).unwrap().join(" ");
        assert!(profile.contains("\"/contrats\"=\"read\"") && !profile.contains("\"none\""), "{profile}");
        assert!(profile.contains(&format!("{}=\"write\"", toml_string(&cwd))), "{profile}");
        assert!(profile.contains("permissions.alfred_skills.network.enabled=true"), "{profile}");
        assert!(fence_profile(&StartOptions { autonomy: Autonomy::Auto, ..options }, false).is_none());
    }

    /// Conversation de page : Codex ne montre aucun de ses skills (liste et skills livrés) ; une autre garde les siens.
    #[test]
    fn a_page_conversation_sees_no_codex_skill() {
        let page = StartOptions { given_skills_only: true, ..StartOptions::default() };
        assert_eq!(
            process_config(&page)[..4],
            ["-c", "skills.include_instructions=false", "-c", "skills.bundled.enabled=false"].map(String::from)
        );
        // Alfred garde ses skills (limite d’Alfred retirée le 2026-12-22).
        let owner = crate::agents::agent_reserved::Reserved { agent: "mails".into(), name: "Mails".into(), skills: vec!["olk".into()] };
        let alfred = StartOptions { hands_off: true, reserved: vec![owner], autonomy: Autonomy::Workspace, ..StartOptions::default() };
        // Sous Windows, le bac à sable s’y ajoute.
        assert_eq!(process_config(&alfred).is_empty(), !cfg!(windows));
        assert_eq!(fence_profile(&alfred, false), None, "aucun dossier de skill n’est fermé à Alfred");
        assert!(process_config(&StartOptions::default()).is_empty());
    }

    /// Séquence réelle de `codex app-server` 0.169 (2026-11-30) : le modèle par défaut est refusé pour le compte.
    /// Codex accuse réception (élément `userMessage` avec notre `clientId`), annonce l’erreur, puis finit le tour en
    /// `failed`. Le tour doit finir en erreur avec ce motif, pas comme un tour réussi et vide.
    #[test]
    fn a_refused_model_ends_the_turn_in_error_with_its_reason() {
        let mut client = None;
        let mut errors = Vec::new();
        let mut end = None;
        for line in include_str!("fixtures/model-refused.jsonl").lines() {
            let message: Value = serde_json::from_str(line).unwrap();
            let params = &message["params"];
            match message["method"].as_str().unwrap() {
                "item/started" => {
                    if let Some(g::ThreadItem::UserMessageThreadItem { client_id, .. }) =
                        read::<g::ItemStartedNotification>(params).map(|started| started.item)
                    {
                        client = client_id;
                    }
                }
                "error" => {
                    assert!(read::<g::ErrorNotification>(params).is_none());
                    errors.push(error_notice(params).unwrap());
                }
                "turn/completed" => {
                    // Le type généré refuse cette fin de tour : d’où la lecture brute.
                    assert!(read::<g::TurnCompletedNotification>(params).is_none());
                    end = Some(turn_end(params));
                }
                _ => {}
            }
        }
        assert_eq!(client.as_deref(), Some("t1"), "l’accusé « en traitement » est lu");
        assert_eq!(errors.len(), 1);
        assert!(!errors[0].will_retry);
        assert!(errors[0].message.contains("is not supported"));
        let (turn, failure) = end.expect("fin de tour");
        assert!(turn.is_some());
        assert!(failure.unwrap().contains("is not supported"));
        assert_eq!(turn_end(&json!({ "turn": { "id": "t", "status": "completed", "error": null } })).1, None);
        assert_eq!(turn_end(&json!({})), (None, None));
    }

    #[test]
    fn the_plan_update_becomes_the_plan() {
        let params = json!({ "threadId": "t", "turnId": "u", "explanation": null, "plan": [
            { "step": "Lire le guide", "status": "completed" },
            { "step": "Créer la page", "status": "inProgress" },
            { "step": "Vérifier", "status": "pending" },
        ] });
        assert_eq!(
            plan_from_update(&params).unwrap(),
            vec![
                PlanStep { text: "Lire le guide".into(), status: PlanStatus::Completed },
                PlanStep { text: "Créer la page".into(), status: PlanStatus::InProgress },
                PlanStep { text: "Vérifier".into(), status: PlanStatus::Pending },
            ]
        );
        assert_eq!(plan_from_update(&json!({})), None);
    }

    #[test]
    fn modes_become_codex_policies() {
        let roots = vec!["/projet".to_string()];
        let (approval, sandbox, turn) = policy(Autonomy::Workspace, &roots, false, false);
        assert_eq!((approval, sandbox), (json!("on-request"), json!("workspace-write")));
        assert_eq!(
            turn,
            json!({ "type": "workspaceWrite", "writableRoots": ["/projet"], "networkAccess": true,
                    "excludeSlashTmp": true, "excludeTmpdirEnvVar": true })
        );
        // « Accord à chaque action » : une carte par action, partout ; acceptée, l’action écrit dans le dossier.
        for windows in [false, true] {
            let (approval, sandbox, strict) = policy(Autonomy::Strict, &roots, false, windows);
            assert_eq!((approval, sandbox), (json!("untrusted"), json!("workspace-write")), "windows : {windows}");
            assert_eq!(strict, turn, "windows : {windows}");
        }
        assert_eq!(policy(Autonomy::Auto, &roots, false, false).1, json!("danger-full-access"));
        assert_eq!(policy(Autonomy::Ask, &roots, false, false).0, json!("on-request"));
        assert_eq!(policy(Autonomy::Ask, &roots, false, true).1, json!("danger-full-access"));
        assert_eq!(policy(Autonomy::Workspace, &roots, false, true).1, json!("workspace-write"));
        assert_eq!(policy(Autonomy::Auto, &roots, true, false).1, json!("read-only"));
    }

    /// Windows : un bac à sable sans droits d’administrateur, sauf si l’utilisateur a choisi le sien.
    #[test]
    fn windows_gets_a_sandbox_unless_the_user_chose_one() {
        let sandbox = |config: &str| windows_sandbox(Some(&toml::from_str(config).unwrap())).join(" ");
        for config in ["", "model = \"m\"\n[windows]\nallow_mxc = false"] {
            let chosen = sandbox(config);
            assert!(chosen.contains("windows.sandbox=\"unelevated\"") && chosen.contains("features.prefer_mxc=true"), "{chosen}");
        }
        assert_eq!(windows_sandbox(None).join(" "), sandbox(""));
        let unelevated = sandbox("[windows]\nsandbox = \"unelevated\"");
        assert!(unelevated.contains("prefer_mxc") && !unelevated.contains("windows.sandbox"), "{unelevated}");
        for config in ["[windows]\nsandbox = \"elevated\"", "[windows]\nsandbox = \"mxc\"", "[features]\nelevated_windows_sandbox = true"] {
            assert!(sandbox(config).is_empty(), "{config}");
        }
        let rule = "invalid thread settings override: invalid value for `sandbox_mode`: `DangerFullAccess` is not in the allowed set [ReadOnly, WorkspaceWrite] (set by C:\\ProgramData\\OpenAI\\Codex\\requirements.toml)";
        let shown = imposed(rule).unwrap().message;
        assert!(shown.starts_with("Une règle de ce poste") && shown.ends_with("requirements.toml)"), "{shown}");
        assert!(imposed("délai").is_none());
    }

    #[test]
    fn sent_parameters_are_checked_by_the_generated_types() {
        assert!(typed::<g::TurnStartParams>(json!({ "threadId": "t", "input": input("Bonjour", &[]) })).is_ok());
        assert!(typed::<g::TurnStartParams>(json!({ "input": "pas une liste" })).is_err());
        let files = [
            InputFile { path: "/tmp/a.png".into(), name: "a.png".into(), mime_type: None },
            InputFile { path: "/tmp/b.pdf".into(), name: "b.pdf".into(), mime_type: None },
        ];
        let sent = input("Regarde", &files);
        assert_eq!(sent[1], json!({ "type": "localImage", "path": "/tmp/a.png" }));
        assert!(sent[0]["text"].as_str().unwrap().ends_with("Fichiers joints :\n- /tmp/b.pdf"));
    }

    #[test]
    fn thread_items_become_activities() {
        let item: g::ThreadItem = serde_json::from_value(json!({
            "type": "fileChange", "id": "f1", "status": "completed",
            "changes": [
                { "path": "a.txt", "kind": { "type": "update" }, "diff": "--- a\n+++ b\n-x\n+y\n+z\n" },
                { "path": "rapport.pdf", "kind": { "type": "add" }, "diff": "1\n2\n" }
            ]
        }))
        .unwrap();
        let activity = activity_from_item(&item, true).unwrap();
        assert_eq!(activity.kind, ActivityKind::File);
        let actions = activity.actions.unwrap();
        assert_eq!((actions[0].added, actions[0].removed), (Some(2), Some(1)));
        assert_eq!((actions[1].added, actions[1].removed), (Some(2), Some(0)));
        assert_eq!(activity.files, Some(vec!["rapport.pdf".to_string()]));

        let command: g::ThreadItem = serde_json::from_value(json!({
            "type": "commandExecution", "id": "c1", "command": "cat a.txt", "cwd": "/projet", "status": "inProgress",
            "source": "agent", "commandActions": [{ "type": "read", "command": "cat a.txt", "name": "a.txt", "path": "/projet/a.txt" }]
        }))
        .unwrap();
        let activity = activity_from_item(&command, false).unwrap();
        assert_eq!(activity.status, ActivityStatus::Running);
        assert_eq!(activity.actions.unwrap()[0].path.as_deref(), Some("/projet/a.txt"));
    }

    /// Image créée par Codex : le chemin du fichier enregistré passe avant les données en ligne, qui ne survivent pas à
    /// l’enregistrement du relevé.
    #[test]
    fn a_generated_image_is_shown_from_its_saved_file() {
        let activity = |value: Value, completed| {
            activity_from_item(&serde_json::from_value::<g::ThreadItem>(value).unwrap(), completed).expect("activité")
        };
        let running = activity(json!({ "type": "imageGeneration", "id": "i1", "status": "in_progress", "result": "" }), false);
        assert_eq!((running.kind, running.status, running.images), (ActivityKind::Tool, ActivityStatus::Running, None));
        let saved = activity(
            json!({ "type": "imageGeneration", "id": "i1", "status": "completed", "result": "iVBORw0KGgo=",
                "revisedPrompt": "Un chat", "savedPath": "/codex/generated_images/i1.png" }),
            true,
        );
        // Titre que le relevé reconnaît pour montrer l’image sous la réponse (`producedImages`).
        assert_eq!(saved.title, "Génération d’image");
        assert_eq!(saved.detail.as_deref(), Some("Un chat"));
        assert_eq!(saved.images, Some(vec!["/codex/generated_images/i1.png".to_string()]));
        let stored = activity(
            json!({ "type": "imageGeneration", "id": "i2", "status": "completed", "fileId": "f", "savedPath": "/codex/i2.png" }),
            true,
        );
        assert_eq!(stored.images, Some(vec!["/codex/i2.png".to_string()]));
        let inline = activity(json!({ "type": "imageGeneration", "id": "i3", "status": "completed", "result": "iVBORw0KGgo=" }), true);
        assert_eq!(inline.images, Some(vec!["data:image/png;base64,iVBORw0KGgo=".to_string()]));
        let failed = activity(
            json!({ "type": "imageGeneration", "id": "i4", "status": "completed", "result": "",
                "failure": { "type": "usageLimitExceeded", "limitId": "images" } }),
            true,
        );
        assert_eq!((failed.status, failed.images), (ActivityStatus::Failed, None));
        assert!(failed.content.unwrap().contains("usageLimitExceeded"));
    }

    /// Orienter une réponse accepte les mêmes fichiers qu’un envoi : `turn/steer` prend images et texte.
    #[test]
    fn a_steered_message_carries_its_files() {
        let files = [
            InputFile { path: "/tmp/a.png".into(), name: "a.png".into(), mime_type: None },
            InputFile { path: "/tmp/b.pdf".into(), name: "b.pdf".into(), mime_type: None },
        ];
        let sent = typed::<g::TurnSteerParams>(
            json!({ "threadId": "t", "expectedTurnId": "u", "clientUserMessageId": "m", "input": input("Regarde", &files) }),
        )
        .unwrap();
        assert_eq!(sent["input"][1], json!({ "type": "localImage", "path": "/tmp/a.png" }));
        assert_eq!(sent["input"][0]["text"].as_str().unwrap().matches("/tmp/b.pdf").count(), 1);
    }

    #[test]
    fn commands_and_spawned_agents_become_tasks() {
        let mut tasks = HashMap::new();
        let item = |value: Value| serde_json::from_value::<g::ThreadItem>(value).unwrap();
        let running = item(json!({ "type": "commandExecution", "id": "c1", "command": "npm run dev\n", "cwd": "/projet",
            "status": "inProgress", "source": "agent", "commandActions": [] }));
        let task = track_tasks(&mut tasks, &running, false).pop().unwrap();
        assert_eq!((task.kind, task.title.as_str(), task.background, task.stoppable), (TaskKind::Command, "npm run dev", false, false));
        let failed = item(json!({ "type": "commandExecution", "id": "c1", "command": "npm run dev", "cwd": "/projet",
            "status": "failed", "exitCode": 1, "source": "agent", "commandActions": [] }));
        assert_eq!(track_tasks(&mut tasks, &failed, true)[0].status, TaskStatus::Failed);
        assert!(tasks.is_empty());

        let spawn = item(json!({ "type": "collabAgentToolCall", "id": "s1", "tool": "spawnAgent", "status": "completed",
            "prompt": "Relis le module\npuis réponds", "senderThreadId": "t0", "receiverThreadIds": ["t1"],
            "agentsStates": { "t1": { "status": "pendingInit" } } }));
        let agent = track_tasks(&mut tasks, &spawn, true).pop().unwrap();
        assert_eq!((agent.kind, agent.title.as_str(), agent.background, agent.status), (TaskKind::Agent, "Relis le module", true, TaskStatus::Running));
        let wait = item(json!({ "type": "collabAgentToolCall", "id": "w1", "tool": "wait", "status": "completed",
            "senderThreadId": "t0", "receiverThreadIds": ["t1"], "agentsStates": { "t1": { "status": "completed", "message": "ok" } } }));
        assert_eq!(track_tasks(&mut tasks, &wait, true)[0].status, TaskStatus::Completed);
        assert!(track_tasks(&mut tasks, &wait, true).is_empty());
    }

    #[test]
    fn a_sub_agent_keeps_its_course_out_of_the_conversation() {
        let mut state = State { thread_id: Some("main".into()), ..State::default() };
        let started = serde_json::from_value::<g::ThreadItem>(json!({ "type": "subAgentActivity", "id": "call_1", "kind": "started",
            "model": "gpt-6-luna", "reasoningEffort": "high", "agentThreadId": "t1", "agentPath": "/root/read_file", "startedAtMs": 7 }))
        .unwrap();
        let task = track_tasks(&mut state.tasks, &started, true).pop().unwrap();
        assert_eq!((task.title.as_str(), task.background, task.stoppable, task.started_at), ("read file", true, true, 7));
        assert!(track_child(&mut state, "inconnu", "turn/started", &json!({ "turn": { "id": "u0" } })).is_empty());
        track_child(&mut state, "t1", "turn/started", &json!({ "turn": { "id": "u1" } }));
        assert_eq!(state.child_turns["t1"], "u1");
        let command = json!({ "item": { "type": "commandExecution", "id": "e1", "command": "cat a.txt", "cwd": "/projet",
            "status": "completed", "aggregatedOutput": "bonjour", "commandActions": [], "source": "agent" } });
        let events = track_child(&mut state, "t1", "item/completed", &command);
        assert!(matches!(&events[..], [HarnessEvent::TaskActivity { task_id, activity }]
            if task_id == "t1" && activity.content.as_deref() == Some("bonjour")));
        let said = json!({ "item": { "type": "agentMessage", "id": "m1", "text": "bonjour" } });
        // Son texte va dans sa tâche, après ses outils ; c’est aussi son compte rendu.
        assert!(matches!(&track_child(&mut state, "t1", "item/completed", &said)[..], [HarnessEvent::TaskText { task_id, item_id, content, replace: Some(true) }, HarnessEvent::Task(task)]
            if task_id == "t1" && item_id == "m1" && content == "bonjour" && task.result.as_deref() == Some("bonjour")));
        let ended = track_child(&mut state, "t1", "turn/completed", &json!({ "turn": { "id": "u1", "status": "completed" } }));
        assert!(matches!(&ended[..], [HarnessEvent::Task(task)] if task.status == TaskStatus::Completed));
        assert!(state.child_turns.is_empty());
    }

    /// Fini pendant une réponse, le résultat reste à rendre ; un `wait` qui le cite l’a donné (AP-138).
    #[test]
    fn a_result_stays_until_a_wait_reads_it() {
        let mut state = State { thread_id: Some("main".into()), turn_id: Some("autre".into()), ..State::default() };
        let mut task = AgentTask::new("t1", TaskKind::Agent, "Relire");
        task.finish(TaskStatus::Completed, None);
        state.tasks.insert("t1".into(), task);
        let item = |value: Value| serde_json::from_value::<g::ThreadItem>(value).unwrap();
        assert!(keep_result(&mut state, "t1"));
        assert_eq!(state.unreported.len(), 1);
        let wait = item(json!({ "type": "collabAgentToolCall", "id": "w1", "tool": "wait", "status": "completed",
            "senderThreadId": "main", "receiverThreadIds": ["t1"], "agentsStates": { "t1": { "status": "completed" } } }));
        note_read(&mut state, &wait, true);
        assert!(state.unreported.is_empty());
        // La fin du sous-agent, arrivée après le `wait`, ne le remet pas ; relancé, il rendra de nouveau.
        assert!(!keep_result(&mut state, "t1"));
        track_child(&mut state, "t1", "turn/started", &json!({ "turn": { "id": "u2" } }));
        track_child(&mut state, "t1", "turn/completed", &json!({ "turn": { "id": "u2", "status": "completed" } }));
        assert!(keep_result(&mut state, "t1"));
    }

    /// Jetons d’un appel du modèle (AP-17) : `tokenUsage.last` ; un champ manquant, rien.
    #[test]
    fn last_usage_reads_the_last_call() {
        let params = json!({ "threadId": "t", "turnId": "u", "tokenUsage": {
            "total": { "inputTokens": 900, "outputTokens": 90 }, "last": { "inputTokens": 300, "outputTokens": 30 } } });
        assert_eq!(last_usage(&params), Some((300, 30)));
        assert_eq!(last_usage(&json!({ "tokenUsage": { "last": { "inputTokens": 1 } } })), None);
    }
}
