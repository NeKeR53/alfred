use super::*;
use crate::agents::conversations::handle;
use std::sync::Arc;

const HOUR: i64 = 3_600_000;

fn turn(id: usize, started: i64) -> Value {
    json!({
        "id": format!("t{id}"), "status": "done", "startedAt": started, "endedAt": started + 9_000,
        "user": { "text": format!("Demande {id}"), "attachments": [], "contexts": [] },
        "items": [{ "kind": "message", "id": format!("m{id}"), "content": format!("Réponse {id}") }],
    })
}

/// Un fil de `count` échanges, un toutes les `step` heures, le dernier maintenant.
fn thread(id: &str, count: usize, step: i64, now: i64) -> Value {
    let turns: Vec<Value> = (0..count).map(|n| turn(n, now - (count - 1 - n) as i64 * step * HOUR)).collect();
    json!({
        "id": id, "title": "Bonjour", "provider": "claude", "agent": "courrier", "cwd": "/e", "autonomy": "ask", "createdAt": 1,
        "updatedAt": now, "archived": false, "unread": false, "started": true, "thread": true, "sessionId": "s", "turns": turns,
    })
}

fn keep(state: &AppState, conversation: &Value) {
    let space = state.space().unwrap().key();
    save(&state.app_db().unwrap(), conversation["id"].as_str().unwrap(), &space, &conversation.to_string(), &header_of(conversation)).unwrap();
}

fn kept(state: &AppState, id: &str) -> Value {
    serde_json::from_str(&read(&state.app_db().unwrap(), id).unwrap().unwrap()).unwrap()
}

fn archives(state: &AppState, thread: &str) -> Vec<Value> {
    let db = state.app_db().unwrap();
    let mut statement = db.prepare("SELECT data FROM conversations WHERE json_extract(header, '$.archive.of') = ?1 ORDER BY id").unwrap();
    let rows = statement.query_map([thread], |row| row.get::<_, String>(0)).unwrap();
    rows.map(|text| serde_json::from_str(&text.unwrap()).unwrap()).collect()
}

fn ids(conversation: &Value) -> Vec<String> {
    conversation["turns"].as_array().unwrap().iter().map(|turn| turn["id"].as_str().unwrap().to_string()).collect()
}

/// Tous les échanges, archives puis fil : l’ordre d’avant, aucun perdu, aucun en double.
fn whole(state: &AppState, id: &str) -> Vec<String> {
    archives(state, id).iter().chain([&kept(state, id)]).flat_map(ids).collect()
}

fn names(count: usize) -> Vec<String> {
    (0..count).map(|n| format!("t{n}")).collect()
}

async fn tidied(state: &Arc<AppState>, busy: &[&str]) -> Value {
    handle(state, "conversations.tidy", &json!({ "busy": busy })).await.unwrap().unwrap()
}

#[tokio::test]
async fn a_long_thread_keeps_its_last_exchanges_and_loses_none() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let now = chrono::Utc::now().timestamp_millis();
    keep(&state, &thread("fil", 700, 1, now));
    let done = tidied(&state, &[]).await;
    assert_eq!(done["moved"][0]["turns"].as_array().unwrap().len(), 200);
    let live = kept(&state, "fil");
    assert_eq!((ids(&live).len(), live["sessionId"].as_str(), live["thread"].as_bool()), (500, Some("s"), Some(true)));
    assert!(live["archivedUntil"].as_i64().unwrap() < live["turns"][0]["startedAt"].as_i64().unwrap());
    assert_eq!(whole(&state, "fil"), names(700));
    // Une archive par mois, au même agent ; ce n’est pas un fil, et elle ne reprend pas sa session.
    for archive in archives(&state, "fil") {
        assert!(archive["thread"].is_null() && archive["sessionId"].is_null() && archive["agent"] == "courrier", "{archive}");
        let months: std::collections::BTreeSet<String> = archive["turns"].as_array().unwrap().iter().map(month).collect();
        assert_eq!(months.into_iter().collect::<Vec<_>>(), [archive["archive"]["month"].as_str().unwrap()]);
    }
    assert_eq!(tidied(&state, &[]).await["moved"], json!([]), "rien de plus à ranger");
}

#[tokio::test]
async fn exchanges_older_than_thirty_days_leave_but_never_the_current_session() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let now = chrono::Utc::now().timestamp_millis();
    // Un échange par jour pendant 100 jours : trente jours restent.
    keep(&state, &thread("fil", 100, 24, now));
    // Un agent laissé 60 jours : sa dernière session se relit dans son fil.
    let mut rested = thread("repos", 100, 1, now - 60 * DAY_MS);
    rested["session"] = json!({ "turn": "t95", "startedAt": 1, "reason": "stale" });
    keep(&state, &rested);
    tidied(&state, &[]).await;
    let days = ids(&kept(&state, "fil")).len();
    assert!((30..=40).contains(&days), "{days}");
    assert_eq!(ids(&kept(&state, "repos")), ["t95", "t96", "t97", "t98", "t99"]);
    assert_eq!((whole(&state, "fil"), whole(&state, "repos")), (names(100), names(100)));
}

/// Un fil chargé est rangé par son poids, et ses archives aussi.
#[tokio::test]
async fn a_heavy_thread_is_cut_by_its_weight() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let now = chrono::Utc::now().timestamp_millis();
    let mut heavy = thread("fil", 130, 1, now);
    for turn in heavy["turns"].as_array_mut().unwrap() {
        turn["items"][0]["content"] = json!("x".repeat(100_000));
    }
    keep(&state, &heavy);
    tidied(&state, &[]).await;
    assert!(kept(&state, "fil").to_string().len() < 5 * 1024 * 1024);
    assert!(archives(&state, "fil").len() >= 2 && archives(&state, "fil").iter().all(|archive| archive.to_string().len() < 5 * 1024 * 1024));
    let mut all = whole(&state, "fil");
    all.sort_by_key(|id| id[1..].parse::<usize>().unwrap());
    assert_eq!(all, names(130));
}

/// Un fil déjà au-delà de l’ancienne limite (8 Mo) : il s’enregistre, se découpe, et rien ne manque.
#[tokio::test]
async fn a_thread_over_eight_megabytes_is_saved_then_cut_without_loss() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let mut huge = thread("fil", 3_000, 1, chrono::Utc::now().timestamp_millis());
    for turn in huge["turns"].as_array_mut().unwrap() {
        turn["items"][0]["content"] = json!("x".repeat(3_500));
    }
    assert!(huge.to_string().len() > 10 * 1024 * 1024);
    handle(&state, "conversations.save", &json!({ "conversation": huge })).await.unwrap().unwrap();
    tidied(&state, &[]).await;
    assert_eq!(ids(&kept(&state, "fil")).len(), 500);
    let mut all = whole(&state, "fil");
    all.sort_by_key(|id| id[1..].parse::<usize>().unwrap());
    assert_eq!(all, names(3_000));
}

/// Un seul échange plus lourd que le plafond : il reste entier, dans la session en cours comme dans une archive.
#[tokio::test]
async fn one_very_heavy_exchange_stays_whole() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let mut long = thread("fil", 100, 1, chrono::Utc::now().timestamp_millis());
    for heavy in [10, 98] {
        long["turns"][heavy]["items"][0]["content"] = json!("x".repeat(9 * 1024 * 1024));
    }
    handle(&state, "conversations.save", &json!({ "conversation": long })).await.unwrap().unwrap();
    tidied(&state, &[]).await;
    // Le plus récent est dans la session en cours : ses quarante échanges restent.
    assert_eq!(ids(&kept(&state, "fil")), names(100)[60..]);
    assert_eq!(kept(&state, "fil")["turns"][38], long["turns"][98]);
    let filed: Vec<Value> = archives(&state, "fil").iter().flat_map(|archive| archive["turns"].as_array().unwrap().clone()).collect();
    assert!(filed.contains(&long["turns"][10]));
    let mut all = whole(&state, "fil");
    all.sort_by_key(|id| id[1..].parse::<usize>().unwrap());
    assert_eq!(all, names(100));
    assert_eq!(tidied(&state, &[]).await["moved"], json!([]), "il ne tourne pas en rond");
}

/// Une conversation ordinaire n’a pas d’archives : au-delà de 8 Mo, elle s’enregistre encore, en entier.
#[tokio::test]
async fn a_very_long_ordinary_conversation_is_still_saved_whole() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let mut page = thread("page", 100, 1, chrono::Utc::now().timestamp_millis());
    page.as_object_mut().unwrap().remove("thread");
    for turn in page["turns"].as_array_mut().unwrap() {
        turn["items"][0]["content"] = json!("x".repeat(120_000));
    }
    handle(&state, "conversations.save", &json!({ "conversation": page })).await.unwrap().unwrap();
    assert_eq!(tidied(&state, &[]).await["moved"], json!([]));
    assert_eq!(ids(&kept(&state, "page")), names(100));
}

#[tokio::test]
async fn a_busy_thread_an_unfinished_turn_and_other_conversations_stay() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let now = chrono::Utc::now().timestamp_millis();
    keep(&state, &thread("occupe", 700, 1, now));
    let mut running = thread("en-cours", 700, 1, now);
    running["turns"][0]["status"] = json!("running");
    keep(&state, &running);
    let mut page = thread("page", 700, 1, now);
    page.as_object_mut().unwrap().remove("thread");
    keep(&state, &page);
    assert_eq!(tidied(&state, &["occupe"]).await["moved"], json!([]));
    for id in ["occupe", "en-cours", "page"] {
        assert_eq!(ids(&kept(&state, id)).len(), 700, "{id}");
    }
    assert!(!tidied(&state, &[]).await["moved"].as_array().unwrap().is_empty(), "libre, il est rangé");
}

/// Arrêt brutal au milieu : la transaction n’a rien écrit. Et si la coquille réécrit l’ancien fil juste après un
/// rangement, le suivant ne garde aucun double.
#[tokio::test]
async fn a_stop_in_the_middle_loses_nothing_and_doubles_nothing() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let now = chrono::Utc::now().timestamp_millis();
    let before = thread("fil", 700, 1, now);
    keep(&state, &before);
    // L’écriture du fil échoue après celle des archives.
    state.app_db().unwrap().execute_batch(
        "CREATE TRIGGER coupure BEFORE UPDATE OF data ON conversations WHEN NEW.id = 'fil' BEGIN SELECT RAISE(ABORT, 'coupure'); END;",
    ).unwrap();
    assert_eq!(tidied(&state, &[]).await["moved"], json!([]));
    assert_eq!((kept(&state, "fil"), archives(&state, "fil").len()), (before.clone(), 0), "tout avant, ou tout après");
    state.app_db().unwrap().execute_batch("DROP TRIGGER coupure").unwrap();
    tidied(&state, &[]).await;
    keep(&state, &before);
    tidied(&state, &[]).await;
    assert_eq!(whole(&state, "fil"), names(700));
}

#[tokio::test]
async fn an_archive_is_found_by_the_memory_until_the_user_forgets_it() {
    let (state, dir) = crate::accounts::clients::testing::test_state();
    let folder = dir.path().join("memoire");
    handle_memory(&state, json!({ "folder": folder.to_string_lossy(), "enabled": false })).await;
    let now = chrono::Utc::now().timestamp_millis();
    let mut long = thread("fil", 600, 1, now);
    long["turns"][3]["user"]["text"] = json!("Où en est le parc éolien ?");
    keep(&state, &long);
    tidied(&state, &[]).await;
    assert!(!folder.join(files_dir()).exists(), "mémoire éteinte : rien n’est écrit");
    handle_memory(&state, json!({ "enabled": true })).await;
    tidied(&state, &[]).await;
    crate::memory::index::update(&folder, None).unwrap();
    let found = crate::memory::search(&state, &json!({ "query": "eolien" })).unwrap();
    let path = found["hits"][0]["path"].as_str().unwrap_or_default().to_string();
    assert!(path.starts_with(&format!("{}/courrier/fil-", files_dir())), "{found:#}");
    assert!(crate::memory::read(&state, &json!({ "path": path })).unwrap()["content"].as_str().unwrap().contains("Réponse 3"));
    // Oubliée par l’utilisateur, la note ne revient pas ; l’archive reste.
    std::fs::remove_file(folder.join(&path)).unwrap();
    tidied(&state, &[]).await;
    assert!(!folder.join(&path).exists());
    assert_eq!(whole(&state, "fil"), names(600));
}

#[tokio::test]
async fn a_deleted_archive_leaves_the_memory_too() {
    let (state, dir) = crate::accounts::clients::testing::test_state();
    let folder = dir.path().join("memoire");
    handle_memory(&state, json!({ "folder": folder.to_string_lossy(), "enabled": true })).await;
    keep(&state, &thread("fil", 600, 1, chrono::Utc::now().timestamp_millis()));
    tidied(&state, &[]).await;
    let archive = archives(&state, "fil").remove(0);
    let note = folder.join(note_place(&archive).2);
    assert!(note.is_file());
    handle(&state, "conversations.delete", &json!({ "id": archive["id"] })).await.unwrap().unwrap();
    assert!(!note.exists());
}

/// Un fil sur un modèle secret a pu lire un module secret : ses vieux échanges ne vont pas dans la mémoire, que tout agent
/// lit. Sans module secret dans l’espace, ou sur un modèle public, ils y vont, mémoire activée d’office.
#[tokio::test]
async fn the_exchanges_of_a_secret_model_stay_out_of_the_memory() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let folder = crate::memory::settings::default_folder(&state);
    crate::accounts::clients::testing::invoke(&state, "ai.secret.setModel", json!({ "kind": "harness", "provider": "codex", "model": "*", "secret": true })).await.unwrap();
    let manifest = crate::space::api::ModuleManifest { id: "rh".into(), confidentiality: "secret".into(), ..Default::default() };
    state.space().unwrap().write_module(&manifest).unwrap();
    let now = chrono::Utc::now().timestamp_millis();
    let mut secret = thread("fil-secret", 600, 1, now);
    secret["provider"] = json!("codex");
    keep(&state, &secret);
    tidied(&state, &[]).await;
    assert!(!archives(&state, "fil-secret").is_empty() && !folder.exists(), "rangé, mais pas noté");
    keep(&state, &thread("fil", 600, 1, now));
    tidied(&state, &[]).await;
    let noted = crate::memory::files::markdown_files(&folder);
    assert!(!noted.is_empty() && noted.iter().all(|path| !path.contains("fil-secret")), "{noted:?}");
}

fn files_dir() -> &'static str {
    crate::memory::api::EXCHANGES_DIR
}

async fn handle_memory(state: &Arc<AppState>, patch: Value) {
    crate::memory::handle(state, "memory.update", &patch).await.unwrap().unwrap();
}

/// Mesure à la main : `cargo test --lib --release archives -- --ignored --nocapture`.
#[tokio::test]
#[ignore]
async fn measures_the_cost_of_a_long_thread() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let now = chrono::Utc::now().timestamp_millis();
    for count in [100, 500, 1_000, 2_000] {
        let mut long = thread("fil", count, 1, now);
        for turn in long["turns"].as_array_mut().unwrap() {
            turn["items"][0]["content"] = json!("Trois mails pressent. ".repeat(150));
        }
        let started = std::time::Instant::now();
        handle(&state, "conversations.save", &json!({ "conversation": long })).await.unwrap().unwrap();
        let saved = started.elapsed();
        let started = std::time::Instant::now();
        handle(&state, "conversations.get", &json!({ "id": "fil" })).await.unwrap().unwrap();
        let read = started.elapsed();
        let started = std::time::Instant::now();
        let moved = tidied(&state, &[]).await["moved"][0]["turns"].as_array().map_or(0, Vec::len);
        println!("{count} échanges, {} Ko : écrit {saved:?}, ouvert {read:?}, rangé {moved} en {:?}", long.to_string().len() / 1024, started.elapsed());
    }
}

#[test]
fn the_hidden_subject_line_stays_out_of_memory() {
    let turn = serde_json::json!({
        "startedAt": 0,
        "user": { "text": "Où en sont les icônes ?" },
        "items": [{ "kind": "message", "content": "<!-- sujet : Icônes des agents -->\n3 images sont prêtes." }],
    });
    let ports = crate::kernel::ports::Ports::default();
    crate::entry::assembly::connect(&ports);
    let note = super::said(&turn, ports.get::<dyn crate::kernel::contracts::user::Exchanges>().as_ref());
    assert!(note.ends_with("3 images sont prêtes.\n") && !note.contains("sujet"), "{note}");
}
