//! La fiche d’un agent (AP-100) : ses modules le guident, ses autorisations sont le mode du harnais, le micro a sa case, et
//! une fiche d’avant se lit sans rien perdre.

use serde_json::{json, Value};
use crate::kernel::state::AppState;
use crate::agents::agent_roster::{applied_autonomy, bind, card_autonomy, find, microphone, save_by_user, BUILDER};
use crate::accounts::clients::testing::test_state;
use crate::space::api::ModuleManifest;

fn desk() -> (std::sync::Arc<AppState>, tempfile::TempDir) {
    let (state, dir) = test_state();
    for (id, name) in [("notes", "Notes"), ("courses", "Courses")] {
        state.space().unwrap().write_module(&ModuleManifest { id: id.into(), name: name.into(), ..Default::default() }).unwrap();
    }
    (state, dir)
}

fn modules(state: &AppState) -> Vec<String> {
    find(state, "photos").unwrap().unwrap().definition.modules
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_is_attached_at_once_and_only_guides() {
    let (state, _dir) = desk();
    save_by_user(&state, &json!({ "name": "Photos", "mission": "Range les photos." })).unwrap();
    assert!(modules(&state).is_empty());
    let attach = |module: &'static str, detach: bool| {
        let state = state.clone();
        async move { crate::entry::agent_tools::run_tool(&state, "alfred-attache", "attach_module", &json!({ "agent": "photos", "module": module, "detach": detach })).await }
    };
    assert_eq!(attach("Courses", false).await.unwrap()["status"], "active");
    attach("notes", false).await.unwrap();
    assert_eq!(modules(&state), ["courses", "notes"]);
    let charter = bind(&state, "photos-1", "photos").unwrap()["instructions"].as_str().unwrap().to_string();
    assert!(charter.contains("Tes modules : courses, notes.") && charter.contains("un autre module sert"), "{charter}");
    attach("courses", true).await.unwrap();
    assert_eq!(modules(&state), ["notes"]);
    assert!(attach("inconnu", false).await.unwrap_err().message.contains("« inconnu » n’existe pas"));
    // Désinstallé : il reste sur la fiche, qui s’enregistre encore.
    std::fs::remove_dir_all(state.space().unwrap().module_dir("notes")).unwrap();
    save_by_user(&state, &json!({ "id": "photos", "existing": true, "name": "Photos", "mission": "Range.", "modules": ["notes"] })).unwrap();
    assert_eq!(modules(&state), ["notes"]);
}

/// Une fiche avec les cases d’avant se lit ; la case « Réunions » devient le micro, et le reste après un enregistrement.
#[test]
fn an_older_card_keeps_its_microphone() {
    let (state, _dir) = desk();
    for (id, former, listens) in [
        ("scribe", json!({ "capabilities": ["meetings", "db"] }), true),
        ("courrier", json!({ "capabilities": ["clients", "voice"] }), false),
        ("ancien", json!({}), false),
    ] {
        let file = state.space().unwrap().root.join(format!("agents/{id}/agent.json"));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let mut card = former;
        card["name"] = json!(id);
        card["mission"] = json!("Range.");
        std::fs::write(&file, card.to_string()).unwrap();
        assert_eq!(microphone(&state, id), listens, "{id}");
        crate::agents::agent_roster::propose(&state, "alfred-micro", &json!({ "id": id, "mission": "Range et trie." })).unwrap();
        assert_eq!(microphone(&state, id), listens, "{id} enregistré");
        assert!(!std::fs::read_to_string(&file).unwrap().contains("capabilities"));
    }
    save_by_user(&state, &json!({ "name": "Neuf", "mission": "Range." })).unwrap();
    assert!(microphone(&state, "neuf") && microphone(&state, crate::agents::agent_roster::ALFRED) && microphone(&state, BUILDER));
}

/// « Autorisations » : la fiche d’abord, sauf un choix fait dans la conversation ; une page, un passage et un délégué
/// gardent leur mode. Une mission prend celui de l’agent visé.
#[test]
fn the_card_says_the_permission_mode() {
    let (state, _dir) = desk();
    save_by_user(&state, &json!({ "name": "Photos", "mission": "Range.", "autonomy": "auto" })).unwrap();
    assert_eq!(card_autonomy(&state, "photos").as_deref(), Some("auto"));
    assert_eq!(bind(&state, "photos-1", "photos").unwrap()["autonomy"], "auto");
    let mode = |extra: Value| {
        let mut header = json!({ "agent": "photos", "autonomy": "ask" });
        header.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        applied_autonomy(&state, &header).unwrap()
    };
    assert_eq!(mode(json!({})), "auto");
    for own in [json!({ "autonomyOwn": true }), json!({ "origin": { "reference": "automation:x" } }), json!({ "parent": "a" }), json!({ "module": "notes" })] {
        assert_eq!(mode(own.clone()), "ask", "{own}");
    }
    let space = state.space().unwrap().root.to_string_lossy().to_string();
    let data = json!({ "id": "photos-1", "agent": "photos", "autonomy": "ask", "turns": [] }).to_string();
    state.app_db.lock().unwrap().execute("INSERT INTO conversations (id, space, data, updated_at) VALUES ('photos-1', ?1, ?2, 1)", [&space, &data]).unwrap();
    assert_eq!(crate::agents::consents::stored_autonomy(&state, "photos-1"), "auto");

    let refused = save_by_user(&state, &json!({ "id": "photos", "existing": true, "name": "Photos", "mission": "Range.", "autonomy": "libre" }));
    assert!(refused.unwrap_err().message.contains("Autorisations inconnues"));
    save_by_user(&state, &json!({ "id": "photos", "existing": true, "name": "Photos", "mission": "Range.", "autonomy": null })).unwrap();
    assert_eq!((card_autonomy(&state, "photos"), mode(json!({}))), (None, "ask".to_string()));
}

/// Une mission confiée à un agent prend les autorisations de sa fiche ; sans elles, le mode de la conversation qui la confie.
#[test]
fn a_mission_takes_the_mode_of_the_card() {
    use crate::agents::delegation::{claim, delegate, set_coordinator};
    let (state, dir) = desk();
    save_by_user(&state, &json!({ "name": "Photos", "mission": "Range.", "autonomy": "auto" })).unwrap();
    save_by_user(&state, &json!({ "name": "Courrier", "mission": "Trie." })).unwrap();
    let space = state.space().unwrap().root.to_string_lossy().to_string();
    let data = json!({ "id": "coord", "autonomy": "ask", "turns": [] }).to_string();
    state.app_db.lock().unwrap().execute("INSERT INTO conversations (id, space, data, updated_at) VALUES ('coord', ?1, ?2, 1)", [&space, &data]).unwrap();
    set_coordinator(&state, "coord", true, &dir.path().to_string_lossy(), "espace-de-travail").unwrap();
    delegate(&state, "coord", &json!({ "tasks": [
        { "key": "a", "goal": "Range les photos", "agent": "photos" },
        { "key": "b", "goal": "Trie le courrier", "agent": "courrier" },
    ] })).unwrap();
    let ready = claim(&state, None, &[], &[]).unwrap();
    let mode = |agent: &str| ready.iter().find(|task| task["agent"] == agent).unwrap_or_else(|| panic!("{ready:?}"))["autonomy"].clone();
    assert_eq!((mode("photos"), mode("courrier")), (json!("auto"), json!("ask")));
}
