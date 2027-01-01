//! Le premier usage d’AP-165, dans un espace temporaire : « telegram » s’en va, « imessage » reprend son écoute.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::super::successor::successor;
use crate::accounts::clients::testing::test_state;
use crate::kernel::state::AppState;

const LISTEN: &str = "// écoute\nawait api.alfred.notebook_write({ path: 'releve.md', text: 'vu', append: true });\nreturn { idle: true };";

async fn desk() -> (Arc<AppState>, tempfile::TempDir) {
    let (state, dir) = test_state();
    let skill = state.space().unwrap().root.join("skills/tg");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(skill.join("SKILL.md"), "---\nname: tg\ndescription: Lit et envoie les messages Telegram.\n---\n").unwrap();
    for (id, name, skills) in [("telegram", "Telegram", json!(["tg"])), ("imessage", "Messages", json!([]))] {
        let card = json!({ "id": id, "name": name, "mission": "Suit les messages.", "instructions": "Réponds court.", "skills": skills });
        crate::agents::agent_roster::save_by_user(&state, &card).unwrap();
    }
    crate::skills::code_mode::testing::host(&state);
    (state, dir)
}

async fn tool(state: &Arc<AppState>, name: &str, args: Value) -> Value {
    crate::entry::agent_tools::run_tool(state, "fil-alfred", name, &args).await.unwrap()
}

fn listed(state: &AppState) -> Value {
    crate::automations::agent_list(state).unwrap()[0].clone()
}

fn card(state: &AppState, id: &str) -> Option<crate::agents::agent_roster::Agent> {
    crate::agents::agent_roster::find(state, id).unwrap()
}

async fn listening(state: &Arc<AppState>) -> Value {
    crate::agents::agent_roster::bind(state, "fil-telegram", "telegram").unwrap();
    // Le curseur de l’écoute : il part chez le repreneur, puis revient à jour.
    let cursor = json!({ "path": "releve.md", "text": "début" });
    crate::entry::agent_tools::run_tool(state, "fil-telegram", "notebook_write", &cursor).await.unwrap();
    let script = json!({ "path": "scripts/ecoute.ts", "text": LISTEN });
    crate::entry::agent_tools::run_tool(state, "fil-telegram", "notebook_write", &script).await.unwrap();
    crate::entry::agent_tools::run_tool(state, "fil-telegram", "agent_rules", &json!({ "add": "Toujours signer." })).await.unwrap();
    let automation = json!({ "name": "Écoute Telegram", "trigger": { "kind": "continuous" }, "owner": "telegram",
        "action": { "kind": "script", "function": "telegram/scripts/ecoute.ts" } });
    tool(state, "create_automation", automation).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_agent_hands_its_listening_to_its_heir_and_comes_back() {
    let (state, _dir) = desk().await;
    listening(&state).await;
    let space = state.space().unwrap();

    let seen = tool(&state, "remove_agent", json!({ "agent": "telegram", "check": true })).await;
    assert_eq!(seen["automations"][0]["name"], "Écoute Telegram", "{seen}");
    assert_eq!(seen["listening"].as_array().unwrap().len(), 1, "{seen}");
    assert!(card(&state, "telegram").is_some(), "`check` ne change rien");

    let done = tool(&state, "remove_agent", json!({ "agent": "telegram", "heir": "imessage" })).await;
    assert_eq!(done["status"], "removed", "{done}");
    assert!(card(&state, "telegram").is_none());
    let moved = listed(&state);
    assert_eq!((moved["owner"].as_str(), moved["status"].as_str()), (Some("imessage"), Some("active")), "{moved}");
    assert_eq!(moved["action"]["function"], "imessage/scripts/ecoute.ts");
    assert_eq!(card(&state, "imessage").unwrap().definition.skills, ["tg"], "sans le skill, l’écoute ne tournerait plus");
    assert_eq!(successor(&state, "telegram"), "imessage", "un `launch` sous l’ancien nom arrive chez le repreneur");
    // L’écoute tourne chez le repreneur : son passage écrit dans son carnet.
    crate::automations::start(state.clone());
    state.listening.changed();
    let written = crate::agents::agent_roster::notebook_dir(&space, "imessage").join("releve.md");
    tokio::time::timeout(Duration::from_secs(30), async {
        while !std::fs::read_to_string(&written).unwrap_or_default().contains("vu") {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("l’écoute continue sous imessage");

    let back = tool(&state, "restore_agent", json!({ "agent": "telegram" })).await;
    assert_eq!(back["status"], "restored", "{back}");
    assert_eq!(back["automationsKept"], json!([]));
    let restored = listed(&state);
    assert_eq!((restored["owner"].as_str(), restored["action"]["function"].as_str()), (Some("telegram"), Some("telegram/scripts/ecoute.ts")));
    assert_eq!(card(&state, "telegram").unwrap().definition.skills, ["tg"]);
    assert!(card(&state, "imessage").unwrap().definition.skills.is_empty(), "le repreneur rend ce qu’il avait reçu");
    assert!(crate::agents::agent_rules::read(&space, "telegram").contains("Toujours signer."));
    let notebook = crate::agents::agent_roster::notebook_dir(&space, "telegram");
    assert!(notebook.join("scripts/ecoute.ts").is_file() && notebook.join("releve.md").is_file(), "le curseur revient à jour");
    assert_eq!(successor(&state, "telegram"), "telegram");
    crate::automations::shutdown(&state);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_an_heir_automations_are_paused_and_never_deleted() {
    let (state, _dir) = desk().await;
    listening(&state).await;
    let done = tool(&state, "remove_agent", json!({ "agent": "telegram" })).await;
    assert_eq!(done["paused"].as_array().unwrap().len(), 1, "{done}");
    assert!(done["next"].as_str().unwrap().contains("alfred restore_agent --agent telegram"), "{done}");
    // En pause, et son script n’est plus là : la liste le dit.
    assert_eq!(listed(&state)["status"], "invalid");
    tool(&state, "restore_agent", json!({ "agent": "telegram" })).await;
    assert_eq!(listed(&state)["status"], "active");
    // Faits techniques, les seules erreurs.
    for args in [json!({ "agent": "alfred" }), json!({ "agent": "inconnu" }), json!({ "agent": "telegram", "heir": "inconnu" })] {
        assert!(crate::entry::agent_tools::run_tool(&state, "fil-alfred", "remove_agent", &args).await.is_err(), "{args}");
    }
    assert!(card(&state, "telegram").is_some());
}

#[tokio::test]
async fn any_change_of_a_card_is_undone_entirely() {
    let (state, dir) = desk().await;
    let folder = dir.path().join("Rapports");
    std::fs::create_dir_all(&folder).unwrap();
    let before = serde_json::to_value(card(&state, "imessage").unwrap().definition).unwrap();
    let changes = json!({ "id": "imessage", "instructions": "Autre.", "hue": "blue", "memory": false, "folders": [folder], "skills": ["tg"] });
    tool(&state, "propose_agent", changes).await;
    assert_eq!(crate::agents::agent_folders::list(&state, "imessage").unwrap().len(), 1);
    assert!(!crate::memory::settings::load(&state).unwrap().noted("agent:imessage"));

    tool(&state, "widen_agent", json!({ "id": "imessage", "undo": true })).await;
    let after = card(&state, "imessage").unwrap();
    assert_eq!(serde_json::to_value(&after.definition).unwrap(), before);
    assert_eq!(after.instructions.trim_end(), "Réponds court.");
    assert!(crate::agents::agent_folders::list(&state, "imessage").unwrap().is_empty());
    assert!(crate::memory::settings::load(&state).unwrap().noted("agent:imessage"));

    tool(&state, "set_agent_icon", json!({ "agent": "imessage", "icon": "plane" })).await;
    tool(&state, "widen_agent", json!({ "id": "imessage", "undo": true })).await;
    assert_eq!(card(&state, "imessage").unwrap().definition.icon, None);
}
