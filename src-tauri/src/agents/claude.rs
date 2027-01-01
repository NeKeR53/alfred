//! Claude Code : `claude -p` en `stream-json` dans les deux sens. Le processus reste ouvert d’un message à l’autre ;
//! les demandes d’autorisation arrivent comme requêtes de contrôle (`can_use_tool`) et repartent comme réponses.
//! Aucun schéma n’est publié : les messages sont lus d’après les types du SDK, et un message inconnu est ignoré.

mod approvals;
mod arguments;
mod catalog;
mod conversation;
mod driver;
mod events;
mod state;
mod translation;

#[cfg(test)]
pub(super) use arguments::{claude_arguments, claude_options, permission_mode};
#[cfg(test)]
pub(in crate::agents) use arguments::absolute_rule;
pub use catalog::{models, servers};
pub(super) use driver::Claude;

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::Path;

    use serde_json::{json, Value};

    use super::approvals::{decide, Decision};
    use super::arguments::{absolute_rule, claude_arguments, claude_options, permission_mode, ClaudeOptions};
    use super::catalog::catalog;
    use super::state::State;
    use super::translation::{approval_for, child_events, exact_model, result_usage, tool_activity, tool_use, track_task, user_message, ToolUse};
    use crate::agents::event::{HarnessEvent, TaskKind, TaskStatus};
    use crate::agents::session::{Autonomy, StartOptions};

    /// Réponse réelle à `initialize` (`claude` 2.1.355, 2026-12-22), réduite.
    #[test]
    fn the_catalog_gives_each_alias_its_version_and_the_exact_versions() {
        let listed = json!([
            { "value": "default", "resolvedModel": "claude-opus-5-6", "displayName": "Default (recommended)", "description": "Opus 5.6 · For complex work" },
            { "value": "opus", "resolvedModel": "claude-opus-5-6", "displayName": "Opus 5.6", "description": "For complex work", "supportedEffortLevels": ["low", "high"] },
            { "value": "claude-opus-5-5", "resolvedModel": "claude-opus-5-5", "displayName": "Opus 5.5", "description": "For complex work" },
            { "value": "claude-opus-4-8", "resolvedModel": "claude-opus-4-8", "displayName": "Opus 4.8", "overflow": true },
        ]);
        let models = catalog(&listed);
        let shown: Vec<_> = models.iter().map(|model| (model.id.as_str(), model.name.as_str(), model.alias, model.older)).collect();
        assert_eq!(
            shown,
            [
                ("default", "Opus 5.6", true, false),
                ("opus", "Opus 5.6", true, false),
                ("claude-opus-5-6", "Opus 5.6", false, false),
                ("claude-opus-5-5", "Opus 5.5", false, false),
                ("claude-opus-4-8", "Opus 4.8", false, true),
            ]
        );
        assert_eq!(models[2].efforts, ["low", "high"]);
        // CLI sans `resolvedModel` : la version écrite dans la description ; rien n’est inventé sans elle.
        let older = catalog(&json!([
            { "value": "opus", "displayName": "Opus", "description": "Opus 4.6 · Most capable" },
            { "value": "haiku", "displayName": "Haiku", "description": "Fastest" },
        ]));
        assert_eq!(older.iter().map(|model| (model.name.as_str(), model.alias)).collect::<Vec<_>>(), [("Opus 4.6", true), ("Haiku", true)]);
        assert!(catalog(&Value::Null).is_empty());
    }

    #[test]
    fn the_exact_model_drops_the_context_option_and_synthetic_messages() {
        assert_eq!(exact_model("claude-opus-5-5[1m]"), Some("claude-opus-5-5"));
        assert_eq!(exact_model("claude-opus-5-6"), Some("claude-opus-5-6"));
        assert_eq!(exact_model("<synthetic>"), None);
    }

    /// Le message porte l’identifiant du tour : Claude Code le renvoie tel quel dans son écho (`isReplay`, essai réel
    /// du 2026-11-30, `claude` 2.1.323).
    #[test]
    fn the_user_message_carries_the_turn_id_for_its_echo() {
        let turn = "11111111-2222-4333-8444-555555555555";
        let message = user_message("Bonjour", Some(turn));
        assert_eq!(message["uuid"], turn);
        assert_eq!(message["message"]["content"][0]["text"], "Bonjour");
        assert!(user_message("Bonjour", Some("pas-un-uuid")).get("uuid").is_none());
        assert!(user_message("Bonjour", None).get("uuid").is_none());
    }

    /// Page bâtie sur un skill : les CLAUDE.md de l’espace (qui importe AGENTS.md) ne se chargent pas.
    #[test]
    fn a_skill_page_does_not_load_the_space_guide() {
        let sources = |args: Vec<String>| args.windows(2).find(|pair| pair[0] == "--setting-sources").map(|pair| pair[1].clone());
        let without = claude_arguments(&ClaudeOptions { without_project: true, ..ClaudeOptions::default() }, None, None).unwrap();
        assert_eq!(sources(without).as_deref(), Some("user"));
        assert_eq!(sources(claude_arguments(&ClaudeOptions::default(), None, None).unwrap()), None);
    }

    /// Les skills d’une page se lisent sans demande, et rien d’autre : ni écriture, ni autre dossier.
    #[test]
    fn the_skills_of_a_page_are_read_without_a_prompt() {
        assert_eq!(absolute_rule("/espace/skills/meteo/"), "//espace/skills/meteo/**");
        assert_eq!(absolute_rule("C:\\Users\\a\\skills\\meteo"), "//c/Users/a/skills/meteo/**");
        let options = ClaudeOptions { read_dirs: vec!["/espace/skills/meteo".into()], ..ClaudeOptions::default() };
        let allowed: Vec<String> = claude_arguments(&options, Some(4242), None)
            .unwrap()
            .windows(2)
            .filter(|pair| pair[0] == "--allowedTools")
            .map(|pair| pair[1].clone())
            .collect();
        assert_eq!(
            allowed,
            ["Read(//espace/skills/meteo/**)", "Glob(//espace/skills/meteo/**)", "Grep(//espace/skills/meteo/**)", "Bash(alfred:*)"]
        );
    }

    /// Les dossiers accordés au module d’une page se lisent et s’écrivent sans demande ; ils restent seuls.
    #[test]
    fn the_folders_of_a_page_are_written_without_a_prompt() {
        let options = ClaudeOptions { write_dirs: vec!["/Users/a/Rapports".into()], ..ClaudeOptions::default() };
        let allowed: Vec<String> = claude_arguments(&options, None, None)
            .unwrap()
            .windows(2)
            .filter(|pair| pair[0] == "--allowedTools")
            .map(|pair| pair[1].clone())
            .collect();
        assert_eq!(
            allowed,
            ["Read(//Users/a/Rapports/**)", "Glob(//Users/a/Rapports/**)", "Grep(//Users/a/Rapports/**)", "Edit(//Users/a/Rapports/**)"]
        );
    }

    /// Conversation de page : aucun skill ni commande de Claude Code, et l’outil `Skill` refusé.
    #[test]
    fn a_page_conversation_sees_no_claude_skill() {
        let args = claude_arguments(&ClaudeOptions { without_skills: true, ..ClaudeOptions::default() }, None, None).unwrap();
        assert!(args.iter().any(|value| value == "--disable-slash-commands"), "{args:?}");
        assert!(args.windows(2).any(|pair| pair[0] == "--disallowedTools" && pair[1] == "Skill"), "{args:?}");
        // Alfred garde l’outil `Skill` (limite d’Alfred retirée le 2026-12-22) : sans fiche, rien ne lui est fermé.
        let free = claude_arguments(&ClaudeOptions::default(), None, None).unwrap();
        assert!(!free.iter().any(|value| value == "--disable-slash-commands" || value == "--disallowedTools"), "{free:?}");
    }

    /// Agent à fiche avec un seul skill coché : Claude Code le charge, et son dossier et son script passent sans demande.
    /// Les autres skills sont retirés et fermés par ses réglages (AP-102).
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
        std::fs::create_dir_all(home.join(".claude/skills/perso")).unwrap();
        let fence = crate::agents::agent_skill_fence::fence_of(crate::agents::test_skills::<dyn crate::skills::api::SkillCatalog>().as_ref(), &space, &["meteo".into()], &Some(home.clone()));
        let text = |dirs: &[std::path::PathBuf]| dirs.iter().map(|dir| dir.to_string_lossy().to_string()).collect::<Vec<_>>();
        // Comme `Claude::start` avec les options de `session::apply_agent_fence`.
        let settings = crate::agents::agent_native_skills::claude_settings(&space.root, &Some(home.clone()));
        let options = ClaudeOptions {
            given_skills: text(&fence.given),
            closed_dirs: text(&fence.closed),
            settings: settings.as_object().cloned().unwrap(),
            read_dirs: text(&fence.allowed),
            skill_commands: crate::agents::test_skills::<dyn crate::skills::api::SkillCommands>().script_commands(&fence.scripts, &space.root),
            permission_mode: Some("bypassPermissions".into()),
            ..ClaudeOptions::default()
        };
        let args = claude_arguments(&options, Some(4242), None).unwrap();
        let rules = |flag: &str| -> Vec<String> { args.windows(2).filter(|pair| pair[0] == flag).map(|pair| pair[1].clone()).collect() };
        let (allowed, denied) = (rules("--allowedTools"), rules("--disallowedTools"));
        let rule = |path: std::path::PathBuf| absolute_rule(&path.to_string_lossy());
        let skills = space.root.join("skills");
        let meteo = rule(skills.join("meteo"));
        // Une règle cite un chemin avec `/` ou, sous Windows, `\` : la recherche vaut pour les deux.
        let cites = |rule: &str, path: &str| rule.replace('\\', "/").contains(path);
        assert!(!args.iter().any(|value| value == "--disable-slash-commands"), "le skill coché resterait absent : {args:?}");
        assert!(denied.is_empty(), "les refus sont dans les réglages : {denied:?}");
        assert_eq!(rules("--plugin-dir"), text(&fence.given));
        assert_eq!(rules("--settings").len(), 1, "une seule fois : la dernière effacerait les autres");
        let settings: Value = serde_json::from_str(&rules("--settings")[0]).unwrap();
        let listed = |key: &str| -> Vec<String> { settings["permissions"][key].as_array().unwrap().iter().filter_map(Value::as_str).map(str::to_owned).collect() };
        let (closed, commands) = (listed("deny"), listed("allow"));
        assert!(closed.iter().any(|rule| rule.starts_with("Read(") && cites(rule, "skills/secret")), "{closed:?}");
        assert!(!closed.iter().any(|rule| cites(rule, "skills/meteo")), "{closed:?}");
        assert!(allowed.contains(&format!("Read({meteo})")), "{allowed:?}");
        let script = skills.join("meteo").join("scripts").join("run.py");
        // Le chemin nu ou entre guillemets : Claude Code compare la commande telle que le modèle l’écrit.
        let path = script.display().to_string();
        for form in [path.clone(), path.replace('\\', "/"), format!("'{path}'"), format!("\"{path}\"")] {
            assert!(commands.contains(&format!("Bash(python3 {form})")), "{form} : {commands:?}");
        }
        assert!(!allowed.iter().chain(&commands).any(|rule| cites(rule, "skills/secret")), "{commands:?}");
    }

    #[test]
    fn classic_skill_scripts_pass_without_a_prompt_and_nothing_else() {
        let scripts = vec!["/espace/skills/relire/scripts/relire.py".to_string()];
        let options = ClaudeOptions {
            skill_commands: crate::agents::test_skills::<dyn crate::skills::api::SkillCommands>().script_commands(&scripts, Path::new("/espace")),
            ..ClaudeOptions::default()
        };
        let args = claude_arguments(&options, Some(4242), None).unwrap();
        let allowed: Vec<&str> =
            args.windows(2).filter(|pair| pair[0] == "--allowedTools").map(|pair| pair[1].as_str()).collect();
        assert_eq!(allowed[0], "Bash(alfred:*)");
        assert!(allowed.contains(&"Bash(python3 /espace/skills/relire/scripts/relire.py *)"), "{allowed:?}");
        assert!(allowed.contains(&"Bash(python3 skills/relire/scripts/relire.py)"), "{allowed:?}");
        assert!(allowed.iter().all(|rule| *rule == "Bash(alfred:*)" || rule.contains("skills/relire/scripts/relire.py")), "{allowed:?}");
        // Sans la CLI d’Alfred (pas de conversation), aucune règle ; sans skill classique, la CLI seule.
        assert!(!claude_arguments(&options, None, None).unwrap().iter().any(|value| value == "--allowedTools"));
        let alone = claude_arguments(&ClaudeOptions::default(), Some(4242), None).unwrap();
        assert_eq!(alone.iter().filter(|value| *value == "--allowedTools").count(), 1);
    }

    #[test]
    fn claude_arguments_come_only_from_validated_options() {
        let session = claude_arguments(
            &ClaudeOptions {
                model: Some("opus".into()),
                resume: Some("7a0c1c1e-5b0e-4a51-9d0f-0a3b0c9a1f10".into()),
                ..ClaudeOptions::default()
            },
            Some(4242),
            None,
        )
        .unwrap();
        assert!(session.windows(2).any(|pair| pair == ["--permission-mode", "manual"]));
        assert!(session.windows(2).any(|pair| pair == ["--allowedTools", "Bash(alfred:*)"]), "la CLI passe sans demande");
        assert!(!session.iter().any(|value| value.contains("--mcp-config")), "plus de serveur MCP d’Alfred");
        assert!(session.iter().any(|value| value == "--replay-user-messages"), "l’écho accuse réception");

        let one_shot = claude_arguments(
            &ClaudeOptions { one_shot: true, json_schema: Some(json!({ "type": "object" })), ..ClaudeOptions::default() },
            Some(4242),
            None,
        )
        .unwrap();
        assert!(one_shot.windows(2).any(|pair| pair == ["--tools", ""]));
        assert!(!one_shot.iter().any(|value| value.contains("mcpServers")), "un appel unique n’a aucun outil");

        let sandboxed = claude_arguments(&ClaudeOptions { sandbox: true, ..ClaudeOptions::default() }, None, None).unwrap();
        assert!(sandboxed.windows(2).any(|pair| pair[0] == "--settings" && pair[1].contains("\"enabled\":true")));
        assert!(!sandboxed.iter().any(|arg| arg.contains("excludedCommands")));
        let skilled = ClaudeOptions { sandbox: true, skill_commands: vec!["python3 /skills/mails/lire.py *".into()], ..ClaudeOptions::default() };
        let skilled = claude_arguments(&skilled, None, None).unwrap();
        assert!(skilled.iter().any(|arg| arg.contains("\"excludedCommands\":[\"python3 /skills/mails/lire.py *\"]")), "{skilled:?}");
        // « Seulement dans son dossier » : tout le réseau pour un agent, le cœur seul pour une page.
        let network = |options: &StartOptions| {
            let args = claude_arguments(&claude_options(crate::agents::test_skills::<dyn crate::skills::api::SkillCommands>().as_ref(), options, Vec::new()), Some(1), None).unwrap();
            let settings = args.windows(2).find(|pair| pair[0] == "--settings").unwrap()[1].clone();
            let settings: Value = serde_json::from_str(&settings).unwrap();
            assert_eq!(settings["sandbox"]["enabled"], true);
            assert_eq!(settings["sandbox"]["allowUnsandboxedCommands"], false);
            settings["sandbox"]["network"]["allowedDomains"].clone()
        };
        let alfred = StartOptions { autonomy: Autonomy::Workspace, ..StartOptions::default() };
        assert_eq!(network(&alfred), json!(["*"]));
        let page = StartOptions { given_skills_only: true, ..alfred };
        assert_eq!(network(&page), json!(["127.0.0.1:1"]));
        assert_eq!(network(&StartOptions { fenced_agent: Some("mails".into()), ..page }), json!(["*"]));

        for invalid in [
            ClaudeOptions { model: Some("opus; rm -rf /".into()), ..ClaudeOptions::default() },
            ClaudeOptions { resume: Some("../../etc".into()), ..ClaudeOptions::default() },
            ClaudeOptions { permission_mode: Some("root".into()), ..ClaudeOptions::default() },
            ClaudeOptions { add_dirs: vec!["/dossier/absent".into()], ..ClaudeOptions::default() },
        ] {
            assert!(claude_arguments(&invalid, None, None).is_err());
        }
    }

    /// Les consignes multilignes partent par fichier : aucun argument ne porte de saut de ligne, ce qui empêcherait
    /// de lancer un `claude.cmd` sous Windows.
    #[test]
    fn instructions_go_through_a_file() {
        let options = ClaudeOptions {
            append_system_prompt: Some("Première ligne.\nDeuxième ligne.".into()),
            ..ClaudeOptions::default()
        };
        let file = Path::new("/donnees/consignes/session.md");
        let args = claude_arguments(&options, Some(4242), Some(file)).unwrap();
        assert!(args.windows(2).any(|pair| pair[0] == "--append-system-prompt-file" && pair[1] == file.to_string_lossy()));
        assert!(!args.iter().any(|value| value == "--append-system-prompt"));
        assert!(!args.iter().any(|value| value.contains('\n') || value.contains('\r')), "{args:?}");
        assert!(claude_arguments(&options, None, None).is_err(), "sans fichier, les consignes ne partent pas");
    }

    /// Les skills de l’espace s’ajoutent après le contrôle de taille (`StartOptions::validate`) : avec un long
    /// historique, ils ne doivent pas empêcher la session de s’ouvrir.
    #[test]
    fn skills_added_to_a_long_history_do_not_block_the_session() {
        let options = ClaudeOptions { append_system_prompt: Some("a".repeat(230_000)), ..ClaudeOptions::default() };
        assert!(claude_arguments(&options, None, Some(Path::new("/donnees/consignes/session.md"))).is_ok());
    }

    #[test]
    fn modes_become_permission_decisions() {
        assert_eq!(permission_mode(Autonomy::Auto), "bypassPermissions");
        assert_eq!(permission_mode(Autonomy::Strict), "manual");
        assert_eq!(permission_mode(Autonomy::Workspace), "acceptEdits");
        assert_eq!(decide("mcp__alfred__lire", Autonomy::Strict, false), Decision::Ask, "plus d’outil MCP d’Alfred autorisé d’office");
        assert_eq!(decide("Bash", Autonomy::Ask, false), Decision::Ask);
        assert_eq!(decide("Bash", Autonomy::Auto, false), Decision::Allow);
        assert!(matches!(decide("Write", Autonomy::Workspace, false), Decision::Deny(_)));
        assert!(matches!(decide("Bash", Autonomy::Ask, true), Decision::Deny(_)));
        assert!(matches!(decide("AskUserQuestion", Autonomy::Auto, false), Decision::Deny(_)));
        assert_eq!(decide("TodoWrite", Autonomy::Workspace, false), Decision::Allow);
        assert_eq!(decide("TodoWrite", Autonomy::Strict, false), Decision::Allow);
    }

    #[test]
    fn the_todo_list_becomes_the_plan_and_leaves_the_transcript() {
        use super::super::event::{PlanStatus, PlanStep};
        let input = json!({ "todos": [
            { "content": "un", "status": "completed", "activeForm": "un" },
            { "content": "deux", "status": "in_progress", "activeForm": "deux" },
            { "content": "trois", "status": "pending", "activeForm": "trois" },
        ] });
        assert_eq!(
            tool_use("t1", "TodoWrite", &input),
            ToolUse::Plan(HarnessEvent::Plan { steps: vec![
                PlanStep { text: "un".into(), status: PlanStatus::Completed },
                PlanStep { text: "deux".into(), status: PlanStatus::InProgress },
                PlanStep { text: "trois".into(), status: PlanStatus::Pending },
            ] })
        );
        assert_eq!(tool_use("t2", "TodoWrite", &json!({})), ToolUse::Hidden);
        assert_eq!(tool_use("t3", "ToolSearch", &json!({ "query": "select:TodoWrite", "max_results": 1 })), ToolUse::Hidden);
        assert!(matches!(tool_use("t4", "ToolSearch", &json!({ "query": "select:WebFetch" })), ToolUse::Activity(_)));
        assert!(matches!(tool_use("t5", "Bash", &json!({ "command": "ls" })), ToolUse::Activity(_)));
    }

    #[test]
    fn tools_are_described_in_french() {
        let grep = tool_activity("t1", "Grep", &json!({ "pattern": "TODO", "path": "src" }));
        assert_eq!(grep.title, "Recherche");
        assert_eq!(grep.detail.as_deref(), Some("TODO · src"));
        assert_eq!(tool_activity("t3", "mcp__github__create_issue", &json!({})).title, "Outil · github / create_issue");
        let card = approval_for("c", "Bash", &json!({ "command": "rm -rf build" }), false);
        assert_eq!(card.title, "Exécuter une commande");
        assert_eq!(card.detail.as_deref(), Some("rm -rf build"));
        assert_eq!(card.options.len(), 2);
    }

    /// Lignes relevées avec `claude` 2.1.323 le 2026-11-25 (commande de fond, sous-agent et sa commande).
    #[test]
    fn background_tasks_are_followed_until_they_end() {
        let mut tasks = HashMap::new();
        let started = json!({ "type": "system", "subtype": "task_started", "task_id": "bau40v0zv", "tool_use_id": "toolu_1",
            "description": "Sleep 40 seconds then echo fini", "is_backgrounded": true, "task_type": "local_bash" });
        let task = track_task(&mut tasks, &started).unwrap();
        assert_eq!((task.kind, task.background, task.status, task.stoppable), (TaskKind::Command, true, TaskStatus::Running, true));
        assert_eq!(task.title, "Sleep 40 seconds then echo fini");
        let agent = json!({ "type": "system", "subtype": "task_started", "task_id": "a9c5", "description": "Sleep 20 then reply ok",
            "subagent_type": "general-purpose", "is_backgrounded": true, "spawn_depth": 1, "task_type": "local_agent" });
        assert_eq!(track_task(&mut tasks, &agent).unwrap().kind, TaskKind::Agent);
        // La commande du sous-agent reste avec lui.
        let nested = json!({ "type": "system", "subtype": "task_started", "task_id": "bd42", "owned_by_subagent": true,
            "description": "Wait 20 seconds", "is_backgrounded": false, "parent_task_id": "a9c5", "task_type": "local_bash" });
        assert_eq!(track_task(&mut tasks, &nested), None);
        assert_eq!(track_task(&mut tasks, &json!({ "subtype": "task_notification", "task_id": "bd42", "status": "completed" })), None);
        let updated = json!({ "subtype": "task_updated", "task_id": "a9c5", "patch": { "status": "completed", "end_time": 1795596763579u64 } });
        let done = track_task(&mut tasks, &updated).unwrap();
        assert_eq!((done.status, done.ended_at), (TaskStatus::Completed, Some(1795596763579)));
        // La notification qui suit ne répète pas une fin déjà annoncée.
        assert_eq!(track_task(&mut tasks, &json!({ "subtype": "task_notification", "task_id": "a9c5", "status": "completed" })), None);
        let stopped = track_task(&mut tasks, &json!({ "subtype": "task_notification", "task_id": "bau40v0zv", "status": "stopped" })).unwrap();
        assert_eq!(stopped.status, TaskStatus::Stopped);
        assert!(tasks.is_empty());
        let foreground = json!({ "subtype": "task_started", "task_id": "f1", "description": "Build", "is_backgrounded": false, "task_type": "local_bash" });
        assert!(!track_task(&mut tasks, &foreground).unwrap().background);
        let moved = track_task(&mut tasks, &json!({ "subtype": "task_updated", "task_id": "f1", "patch": { "is_backgrounded": true } })).unwrap();
        assert!(moved.background && moved.status == TaskStatus::Running);
    }

    /// Le texte et les outils d’un sous-agent vont dans sa tâche, dans l’ordre ; son analyse et ce qu’on lui écrit restent
    /// dehors (AP-142).
    #[test]
    fn a_sub_agent_gives_its_text_and_tools_in_order() {
        let mut state = State::default();
        state.owners.insert("toolu_agent".into(), "a1".into());
        let line = |kind: &str, uuid: &str, content: Value| {
            json!({ "type": kind, "uuid": uuid, "parent_tool_use_id": "toolu_agent", "message": { "id": "msg_1", "content": content } })
        };
        let mut seen = child_events(&mut state, &line("user", "u0", json!([{ "type": "text", "text": "Ta mission" }])));
        assert!(seen.is_empty(), "{seen:?}");
        seen.extend(child_events(&mut state, &line("assistant", "u1", json!([{ "type": "thinking", "thinking": "hum" }]))));
        seen.extend(child_events(&mut state, &line("assistant", "u2", json!([{ "type": "text", "text": "Je lis." }]))));
        seen.extend(child_events(&mut state, &line("assistant", "u3", json!([{ "type": "tool_use", "id": "t1", "name": "Read", "input": { "file_path": "a.txt" } }]))));
        seen.extend(child_events(&mut state, &line("assistant", "u4", json!([{ "type": "text", "text": "Fini." }]))));
        assert!(matches!(&seen[..], [
            HarnessEvent::TaskText { task_id, item_id: first, content, replace: Some(true) },
            HarnessEvent::TaskActivity { .. },
            HarnessEvent::TaskText { item_id: second, .. },
        ] if task_id == "a1" && content == "Je lis." && first != second), "{seen:?}");
    }

    /// Jetons du tour (AP-17) : l’usage du message `result`, cache compris ; sans usage lisible, rien.
    #[test]
    fn result_usage_counts_cache_and_never_guesses() {
        let message = json!({ "type": "result", "usage": { "input_tokens": 10, "cache_creation_input_tokens": 100,
            "cache_read_input_tokens": 1000, "output_tokens": 50 } });
        assert_eq!(result_usage(&message), Some(HarnessEvent::Usage { input: 1110, output: 50 }));
        assert_eq!(result_usage(&json!({ "type": "result" })), None);
        assert_eq!(result_usage(&json!({ "usage": { "input_tokens": 3 } })), None);
    }
}
