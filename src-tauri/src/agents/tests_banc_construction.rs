//! Cœur du banc de construction (`scripts/banc/`), ignoré par défaut : un Alfred sans fenêtre, avec un espace, un
//! dossier de données et un trousseau à lui. Il ne pose aucune question et ne juge rien : le banc le pilote par le pont
//! de développement (`/__dev/invoke`), avec la vraie interface dans un navigateur sans écran.
//! Lancé par `node scripts/banc/banc.mjs` ; à la main :
//! `BANC_DOSSIER=<dossier> ALFRED_TEST_EXE=<alfred de développement> cargo test --lib agents::tests_banc_construction -- --ignored`.
//! Il écrit `coeur.json` (port, jeton du juge) dans ce dossier et s’arrête quand le fichier `arret` y paraît.

use std::path::PathBuf;
use std::time::Duration;

use serde_json::json;

use crate::kernel::state::{AppState, ServerInfo};

/// Conversation du juge : elle lance les commandes de la CLI `alfred` (`check`…) comme Builder.
const JUGE: &str = "banc-juge";

#[tokio::test(flavor = "multi_thread")]
#[ignore = "cœur du banc de construction, lancé par scripts/banc/banc.mjs"]
async fn coeur() {
    let dossier = PathBuf::from(std::env::var("BANC_DOSSIER").expect("BANC_DOSSIER manque"));
    let state = AppState::new(&dossier.join("donnees")).unwrap();
    crate::testing::grant_creation(&state);
    // Un port libre, jamais celui de l’instance de développement.
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let _ = state.server.set(ServerInfo { port });
    let router = crate::entry::server::router(state.clone(), true);
    tokio::spawn(async move { axum::serve(listener, router).await });
    let espace = dossier.join("espace");
    let ouvrir = json!({ "path": espace, "name": "Banc", "existing": espace.join("alfred.json").is_file() });
    crate::entry::dispatch::dispatch(state.clone(), "space.open", ouvrir).await.unwrap();
    crate::functions::jobs::start(state.clone());
    crate::functions::module_events::start(state.clone());
    crate::automations::start(state.clone());
    crate::functions::state_refresh::start(state.clone());
    let jeton = uuid::Uuid::new_v4().simple().to_string();
    crate::testing::register_agent(&state, &jeton, JUGE);
    crate::agents::agent_roster::bind_for_test(&state, JUGE, crate::agents::agent_roster::BUILDER);
    std::fs::write(dossier.join("coeur.json"), json!({ "port": port, "jeton": jeton }).to_string()).unwrap();
    while !dossier.join("arret").exists() {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    super::shutdown();
}
