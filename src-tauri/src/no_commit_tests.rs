//! Le dépôt git de l’espace appartient à l’utilisateur : aucune opération d’Alfred n’y crée de commit, de branche ou
//! de référence, ni ne change son index (ce qu’il a préparé pour son prochain commit). Seule la publication d’un
//! module vers un marketplace commite, et seulement `alfred.lock.json` (voir `marketplace`).

use std::path::Path;
use std::sync::Arc;

use serde_json::{json, Value};

use crate::entry::dispatch::dispatch;
use crate::platform::git;
use crate::kernel::state::AppState;

/// Ce que l’utilisateur voit de son dépôt : HEAD, références, index et ce qu’il a préparé, tous les commits.
fn user_state(root: &Path) -> String {
    let run = |args: &[&str]| git::run(root, args).unwrap_or_default();
    [
        run(&["rev-parse", "HEAD"]),
        run(&["for-each-ref"]),
        run(&["ls-files", "-s"]),
        run(&["diff", "--cached"]),
        run(&["log", "--all", "--format=%H %s"]),
        run(&["stash", "list"]),
    ]
    .join("\n--\n")
}

async fn invoke(state: &Arc<AppState>, command: &str, args: Value) -> Value {
    dispatch(state.clone(), command, args.clone())
        .await
        .unwrap_or_else(|error| panic!("{command} {args} : {} {:?}", error.message, error.detail))
}

fn write(root: &Path, relative: &str, content: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn no_operation_of_alfred_commits_nor_touches_the_users_index() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("espace");
    std::fs::create_dir_all(&root).unwrap();
    // Le dépôt de l’utilisateur : un commit, et un fichier préparé (`git add`) pour le suivant.
    git::init(&root).unwrap();
    write(&root, "notes.md", "à moi\n");
    git::commit_all(&root, "Mon travail").unwrap();
    write(&root, "brouillon.md", "préparé\n");
    git::run(&root, &["add", "brouillon.md"]).unwrap();
    write(&root, "brouillon.md", "préparé, puis encore modifié\n");
    let user = user_state(&root);

    let state = AppState::new(&dir.path().join("donnees")).unwrap();
    let path = root.to_string_lossy().to_string();

    // Ouverture : doc, migrations, services inutiles, menu persisté.
    invoke(
        &state,
        "space.open",
        json!({ "path": path, "name": "Atelier" }),
    )
    .await;
    assert!(root.join("AGENTS.md").is_file() && root.join("alfred.json").is_file());
    assert_eq!(user_state(&root), user, "ouverture");

    // Un tour de l’agent, puis son annulation.
    let start = invoke(&state, "space.turnStart", json!({})).await;
    let before = start["tree"].as_str().unwrap_or_else(|| panic!("photo de départ : {start}")).to_string();
    let menu = json!({ "kind": "menu", "label": "Suivi" });
    invoke(
        &state,
        "space.placePage",
        json!({ "title": "Tâches", "target": menu }),
    )
    .await;
    write(
        &root,
        "modules/suivi/pages/taches.tsx",
        "export default function Vue() { return null; }\n",
    );
    let tab = json!({ "kind": "tab", "section": "suivi/principal" });
    invoke(
        &state,
        "space.placePage",
        json!({ "title": "Carnet", "target": tab }),
    )
    .await;
    write(
        &root,
        "modules/suivi/pages/carnet.tsx",
        "export default function Vue() { return null; }\n",
    );
    invoke(
        &state,
        "space.placePage",
        json!({ "title": "Échéances", "target": tab }),
    )
    .await;
    write(
        &root,
        "modules/suivi/pages/echeances.tsx",
        "export default function Vue() { return null; }\n",
    );
    let after = invoke(&state, "space.turnEnd", json!({})).await["tree"]
        .as_str()
        .unwrap()
        .to_string();
    let end = invoke(
        &state,
        "space.turnChanges",
        json!({ "before": before, "after": after }),
    )
    .await;
    assert!(
        end["files"]
            .as_array()
            .unwrap()
            .contains(&json!("modules/suivi/pages/taches.tsx")),
        "{end}"
    );
    assert_eq!(user_state(&root), user, "tour de l’agent");

    // Menu et navigation.
    invoke(
        &state,
        "space.updateLayout",
        json!({ "name": "Atelier de Léa" }),
    )
    .await;
    // Fonctions.
    invoke(
        &state,
        "functions.declare",
        json!({ "module": "suivi", "id": "lister", "description": "Liste." }),
    )
    .await;
    write(
        &root,
        "modules/suivi/functions/lister.ts",
        "export default async function lister() { return []; }\n",
    );
    invoke(
        &state,
        "functions.setTool",
        json!({ "reference": "suivi/lister", "tool": true }),
    )
    .await;
    // Client (service) : création puis suppression.
    let client = json!({ "id": "public", "label": "Public", "baseUrl": "https://public.exemple.com", "auth": { "type": "none" } });
    invoke(&state, "clients.save", json!({ "client": client })).await;
    invoke(&state, "clients.delete", json!({ "id": "public" })).await;
    // Webhook et planification.
    invoke(
        &state,
        "webhooks.declare",
        json!({ "module": "suivi", "id": "paiement", "function": "lister" }),
    )
    .await;
    invoke(
        &state,
        "webhooks.remove",
        json!({ "hook": "suivi/paiement" }),
    )
    .await;
    invoke(
        &state,
        "schedules.declare",
        json!({ "module": "suivi", "id": "matin", "function": "lister", "everyMinutes": 5 }),
    )
    .await;
    invoke(
        &state,
        "schedules.remove",
        json!({ "schedule": "suivi/matin" }),
    )
    .await;
    // Automatisation et son script.
    invoke(
        &state,
        "automations.newScript",
        json!({ "name": "Rapport du soir", "runtime": "python" }),
    )
    .await;
    invoke(
        &state,
        "automations.save",
        json!({ "name": "Rapport", "function": "suivi/lister", "trigger": { "kind": "script" } }),
    )
    .await;
    // Script gardé par l’utilisateur.
    let run = crate::skills::kept_scripts::record(
        &state,
        "conv",
        "return await api.suivi.lister({});",
        &json!({}),
        &Ok(json!({ "result": [] })),
        &["suivi/lister".to_string()],
        5,
    )
    .unwrap();
    invoke(
        &state,
        "scripts.keep",
        json!({ "id": run, "module": "suivi", "name": "total" }),
    )
    .await;
    // Réorganisation : scission d’un module, puis fusion.
    let split = invoke(
        &state,
        "modules.split",
        json!({ "module": "suivi", "pages": ["carnet"], "name": "Notes" }),
    )
    .await;
    let notes = split["module"].as_str().unwrap().to_string();
    invoke(
        &state,
        "modules.merge",
        json!({ "source": notes, "target": "suivi" }),
    )
    .await;
    // Suppression d’une page.
    invoke(
        &state,
        "space.deletePage",
        json!({ "reference": "suivi/echeances" }),
    )
    .await;
    assert_eq!(
        user_state(&root),
        user,
        "réglages, services, webhooks, planifications, automatisations, réorganisation"
    );

    // Réouverture : rien de plus.
    invoke(&state, "space.open", json!({ "path": path })).await;
    assert_eq!(user_state(&root), user, "réouverture");
    assert_eq!(
        std::fs::read_to_string(root.join("brouillon.md")).unwrap(),
        "préparé, puis encore modifié\n"
    );
}
