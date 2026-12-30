//! AP-68 (`docs/agents-et-pastille.md`) : un agent, ses délégués et ses passages d’automatisation s’exécutent avec le même
//! mode qu’Alfred, pour les trois harnais, sous Windows et ailleurs. Un droit accordé n’enlève jamais une capacité.

use std::path::Path;

use serde_json::{json, Value};

use super::claude::{claude_arguments, claude_options, permission_mode};
use super::codex::{fence_profile, policy};
use super::delegation::{self, claim};
use super::opencode::permissions;
use super::session::{apply_agent_fence, apply_scope, Autonomy, StartOptions};
use crate::kernel::app_db::AgentScope;
use crate::accounts::clients::testing::test_state;
use crate::kernel::state::AppState;

fn text(path: &Path) -> String {
    path.to_string_lossy().to_string()
}

/// Agent « Mails », avec le skill `olk` coché et « Écrire dans son dossier » sur sa fiche.
fn mails(state: &AppState) {
    let skill = state.space().unwrap().root.join("skills").join("olk");
    std::fs::create_dir_all(skill.join("scripts")).unwrap();
    std::fs::write(skill.join("SKILL.md"), "---\nname: olk\ndescription: Courrier.\n---\n").unwrap();
    std::fs::write(skill.join("scripts/envoyer.py"), "print(1)\n").unwrap();
    crate::agents::agent_roster::save_by_user(
        state,
        &json!({ "id": "mails", "name": "Mails", "mission": "Trie les mails.", "skills": ["olk"] }),
    )
    .unwrap();
}

/// Options d’une session, telles que `start` les prépare.
fn options(state: &AppState, conversation: &str, autonomy: Autonomy) -> StartOptions {
    let space = state.space().unwrap();
    let scope = crate::kernel::conversation_scope::scope_of(state, conversation);
    let mut options = StartOptions {
        cwd: text(&space.root),
        space_dir: Some(text(&space.root)),
        conversation: Some(conversation.into()),
        autonomy,
        ..StartOptions::default()
    };
    apply_scope(state, &mut options, scope.as_ref());
    apply_agent_fence(state, &mut options);
    options
}

fn passage(state: &AppState, conversation: &str) {
    let scope = AgentScope { module: "automatisation:tri".into(), ..Default::default() };
    crate::kernel::app_db::set_agent_scope(&state.app_db.lock().unwrap(), conversation, &scope).unwrap();
}

/// Un passage garde ce que la fiche accorde : skills, commandes, dossiers. Avant, son périmètre le traitait comme une
/// page, et rien de la fiche n’y valait.
#[test]
fn a_run_keeps_what_the_card_grants() {
    let (state, _dir) = test_state();
    mails(&state);
    for conversation in ["c-mails", "auto-mails"] {
        crate::agents::agent_roster::bind_delegate(&state, conversation, "mails").unwrap();
    }
    passage(&state, "auto-mails");
    let thread = options(&state, "c-mails", Autonomy::Ask);
    let run = options(&state, "auto-mails", Autonomy::Ask);
    assert!(thread.skill_programs.contains(&"olk".to_string()), "{:?}", thread.skill_programs);
    assert_eq!(run.granted(), thread.granted());
    assert_eq!(run.skill_dirs, thread.skill_dirs);
    assert_eq!(run.fenced_agent, thread.fenced_agent);
    // Un passage d’Alfred lui-même garde ses skills ; une page reste tenue à son module.
    passage(&state, "auto-alfred");
    assert!(!options(&state, "auto-alfred", Autonomy::Ask).given_skills_only);
    let page = AgentScope { module: "notes".into(), ..Default::default() };
    crate::kernel::app_db::set_agent_scope(&state.app_db.lock().unwrap(), "page", &page).unwrap();
    assert!(options(&state, "page", Autonomy::Ask).given_skills_only);
}

/// La même politique effective pour Alfred, l’agent, son délégué et son passage, sur chaque harnais et chaque système.
#[test]
fn an_agent_runs_with_the_policy_of_alfred() {
    let (state, _dir) = test_state();
    mails(&state);
    for conversation in ["c-mails", "d-mails", "auto-mails"] {
        crate::agents::agent_roster::bind_delegate(&state, conversation, "mails").unwrap();
    }
    passage(&state, "auto-mails");
    let alfred = options(&state, "c-alfred", Autonomy::Ask);
    for conversation in ["c-mails", "d-mails", "auto-mails"] {
        let agent = options(&state, conversation, Autonomy::Ask);
        for windows in [true, false] {
            // Codex : même accord, même bac à sable ; un agent ajoute seulement les refus de sa fiche.
            assert_eq!(
                policy(agent.autonomy, &agent.roots(), false, windows),
                policy(alfred.autonomy, &alfred.roots(), false, windows),
                "{conversation}, windows : {windows}"
            );
        }
        assert!(fence_profile(&agent, true).is_none(), "Windows : Codex sans bac à sable, comme Alfred");
        // Claude Code : même mode, pas de bac à sable.
        assert_eq!(permission_mode(agent.autonomy), permission_mode(alfred.autonomy));
        let args = claude_arguments(&claude_options(crate::agents::test_skills::<dyn crate::skills::api::SkillCommands>().as_ref(), &agent, Vec::new()), Some(4242), None).unwrap();
        assert!(!args.iter().any(|arg| arg.contains("\"sandbox\"")), "{args:?}");
        // OpenCode : mêmes règles de base.
        assert_eq!(permissions(agent.autonomy, false, true), permissions(alfred.autonomy, false, true));
    }
}

/// Un délégué prend le mode de celle qui le lance, sauf dans une page. Une limite choisie à la main suit aussi.
#[test]
fn a_delegate_takes_the_mode_of_its_coordinator() {
    let (state, _dir) = test_state();
    mails(&state);
    for conversation in ["mode-mails", "mode-limite", "auto-mode"] {
        crate::agents::agent_roster::bind(&state, conversation, "mails").unwrap();
    }
    passage(&state, "auto-mode");
    let space = text(&state.space().unwrap().root);
    // Mode enregistré du fil, quand sa session est fermée.
    state
        .app_db
        .lock()
        .unwrap()
        .execute(
            "INSERT INTO conversations (id, space, updated_at, data) VALUES ('mode-limite', ?1, 0, ?2)",
            rusqlite::params![space, json!({ "id": "mode-limite", "agent": "mails", "autonomy": "workspace" }).to_string()],
        )
        .unwrap();
    crate::agents::consents::TEST_AUTONOMY.lock().unwrap().push(("mode-alfred-total", Autonomy::Auto));
    let one = json!({ "tasks": [{ "key": "a", "goal": "Trier" }] });
    for conversation in ["mode-alfred", "mode-alfred-total", "mode-mails", "mode-limite", "auto-mode"] {
        // Conversation marquée « Répartir le travail » : la seule qui lance encore un worker à part (AP-87).
        if conversation != "auto-mode" {
            delegation::set_coordinator(&state, conversation, true, &space, "complet").unwrap();
        }
        delegation::call(&state, conversation, "delegate", &one).unwrap().unwrap();
    }
    let all: Vec<Value> = claim(&state, None, &[], &[]).unwrap();
    crate::agents::consents::TEST_AUTONOMY.lock().unwrap().retain(|(conversation, _)| *conversation != "mode-alfred-total");
    let mode = |coordinator: &str| all.iter().find(|task| task["coordinator"] == coordinator).unwrap()["autonomy"].clone();
    assert_eq!(mode("mode-alfred"), "ask");
    assert_eq!(mode("mode-alfred-total"), "auto");
    assert_eq!(mode("mode-mails"), "ask");
    assert_eq!(mode("auto-mode"), "ask");
    assert_eq!(mode("mode-limite"), "workspace", "limite posée par l’utilisateur");
}

/// Agents et fils existants : le « Écrire dans son dossier » posé d’office devient une fois le mode d’Alfred ; celui que
/// l’utilisateur a choisi, et celui d’une page, restent.
#[tokio::test(flavor = "multi_thread")]
async fn existing_threads_take_the_mode_of_alfred_once() {
    let (state, _dir) = test_state();
    mails(&state);
    crate::agents::agent_roster::save_by_user(&state, &json!({ "id": "veille", "name": "Veille", "mission": "Lit la presse." })).unwrap();
    let space = text(&state.space().unwrap().root);
    // Fiches d’avant AP-95 : la case « Écrire dans son dossier » y est encore écrite.
    for (id, free) in [("mails", json!(["espace"])), ("veille", json!([]))] {
        let file = state.space().unwrap().root.join("agents").join(id).join("agent.json");
        let mut card: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        card["withoutAsking"] = free;
        std::fs::write(&file, card.to_string()).unwrap();
    }
    let put = |id: &str, data: Value| {
        let mut data = data;
        data["id"] = json!(id);
        data["title"] = json!(id);
        state
            .app_db
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO conversations (id, space, updated_at, data) VALUES (?1, ?2, 0, ?3) ON CONFLICT (id) DO UPDATE SET data = excluded.data, header = NULL",
                rusqlite::params![id, space, data.to_string()],
            )
            .unwrap();
    };
    put("fil-mails", json!({ "agent": "mails", "thread": true, "autonomy": "workspace" }));
    put("fil-veille", json!({ "agent": "veille", "thread": true, "autonomy": "workspace" }));
    put("fil-strict", json!({ "agent": "mails", "autonomy": "strict" }));
    put("page", json!({ "agent": "mails", "autonomy": "workspace", "origin": { "reference": "notes/accueil", "agent": true } }));
    put("fil-alfred", json!({ "autonomy": "workspace" }));
    let modes = || async {
        let listed = crate::agents::conversations::handle(&state, "conversations.list", &json!({})).await.unwrap().unwrap();
        listed.as_array().unwrap().iter().map(|item| (item["id"].as_str().unwrap().to_string(), item["autonomy"].as_str().unwrap().to_string())).collect::<std::collections::BTreeMap<_, _>>()
    };
    let first = modes().await;
    assert_eq!(first["fil-mails"], "ask");
    assert_eq!(first["fil-veille"], "workspace", "sans la case, l’utilisateur l’a choisi");
    assert_eq!(first["fil-strict"], "strict");
    assert_eq!(first["page"], "workspace");
    assert_eq!(first["fil-alfred"], "workspace", "limite d’Alfred, choisie à la main");
    // Choisi ensuite à la main : il reste.
    put("fil-mails", json!({ "agent": "mails", "thread": true, "autonomy": "workspace" }));
    assert_eq!(modes().await["fil-mails"], "workspace");
}

/// Dans un passage, le cœur répond à la place d’une carte que personne ne verrait ; hors d’un passage, rien ne change.
#[test]
fn nobody_waits_for_a_card_in_a_run() {
    use super::unattended::{answer, take, Limits, Request};
    let (state, _dir) = test_state();
    mails(&state);
    crate::agents::agent_roster::bind_delegate(&state, "auto-carte", "mails").unwrap();
    passage(&state, "auto-carte");
    let run = options(&state, "auto-carte", Autonomy::Ask);
    let cwd = state.space().unwrap().root;
    let command = "olk list > /tmp/mails.json && uvx outlook-cli list";
    let ask = |conversation: &str, autonomy: Autonomy, command: &str| {
        answer(&state, Some(conversation), autonomy, &Limits::of(&run), Request::Command { command, cwd: &cwd })
    };
    assert_eq!(ask("auto-carte", Autonomy::Ask, command), Some(Ok(())));
    assert_eq!(ask("c-carte", Autonomy::Ask, command), None, "dans son fil, l’utilisateur répond");
    assert!(take("auto-carte").is_none());
    // Limite choisie à la main : refusé, avec la commande et la raison.
    let refused = ask("auto-carte", Autonomy::Workspace, command).unwrap().unwrap_err();
    assert!(refused.contains("Seulement dans son dossier"), "{refused}");
    // Dossier donné en lecture seule par la fiche : la frontière tient aussi dans un passage.
    std::fs::create_dir_all(cwd.join("contrats/notes")).unwrap();
    let mut limited = options(&state, "auto-carte", Autonomy::Ask);
    limited.agent_folders.push(crate::agents::agent_skill_fence::AgentFolder { path: cwd.join("contrats"), writable: false });
    let module = answer(&state, Some("auto-carte"), Autonomy::Ask, &Limits::of(&limited), Request::Command { command: "rm -r contrats/notes", cwd: &cwd });
    assert!(module.unwrap().unwrap_err().contains("lecture seule"));
    let said = take("auto-carte").unwrap();
    assert!(said.contains("uvx outlook-cli list") && said.contains("rm -r contrats/notes"), "{said}");
    assert!(take("auto-carte").is_none(), "dit une seule fois");
}
