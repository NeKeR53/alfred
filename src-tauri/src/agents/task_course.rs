//! Travaux des sous-agents gardés sur le poste (AP-142) : la tâche (titre, mission, état, compte rendu) et son
//! déroulé (texte et outils, dans l’ordre d’arrivée), dans une table à part de la base d’Alfred. Rien n’est écrit pour
//! une conversation qui n’est pas enregistrée, et tout part avec elle. L’écriture est groupée : une fois toutes les
//! `PAUSE` pendant le travail, puis à sa fin, sur un fil à part.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rusqlite::Connection;
use serde_json::{json, Value};

use super::event::{AgentTask, HarnessEvent, TaskKind};
use crate::agents::adapters::task_course_store as store;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

/// Éléments gardés par travail : les derniers.
pub const MAX_ITEMS: usize = 100;
/// Caractères gardés d’un texte, d’une mission ou d’un compte rendu (`MAX_ACTIVITY_CONTENT` de l’interface).
const MAX_TEXT: usize = 32_000;
/// Caractères gardés de la sortie d’un outil (`MAX_STORED_ACTIVITY_CONTENT` de l’interface).
const MAX_OUTPUT: usize = 4_000;
/// Travaux finis gardés par conversation : les plus récents.
const KEPT_FINISHED: usize = 50;
const PAUSE: Duration = Duration::from_secs(2);

/// Ce qui attend d’être écrit d’un travail.
#[derive(Default)]
struct Waiting {
    task: Option<Value>,
    /// Éléments nouveaux ou changés, dans l’ordre d’arrivée ; un texte sans `whole` s’ajoute à celui déjà écrit.
    items: Vec<Value>,
    cut: bool,
}

#[derive(Default)]
struct Courses {
    waiting: Mutex<HashMap<(String, String), Waiting>>,
    /// Une écriture groupée est prévue.
    planned: AtomicBool,
    /// Une écriture à la fois : l’ordre des éléments est gardé.
    writing: Mutex<()>,
}

/// Les travaux d’une instance d’Alfred.
fn courses(state: &AppState) -> Arc<Courses> {
    state.part()
}

pub fn migrate(db: &Connection) -> AppResult<()> {
    store::create_table(db)
}

/// À l’ouverture d’Alfred, un travail resté « en cours » est arrêté : son processus est parti avec l’instance d’avant.
pub fn interrupt(db: &Connection) -> AppResult<()> {
    store::stop_running(db)
}

/// Garde les derniers caractères d’un texte ; vrai si le début est parti.
fn keep_end(text: &mut String, limit: usize) -> bool {
    let Some((start, _)) = text.char_indices().rev().nth(limit - 1) else { return false };
    if start == 0 {
        return false;
    }
    text.drain(..start);
    true
}

fn bound(object: &mut Value, key: &str, limit: usize) -> bool {
    match object.get_mut(key) {
        Some(Value::String(text)) => keep_end(text, limit),
        _ => false,
    }
}

/// Ajoute un élément, ou complète celui du même identifiant ; au-delà de `MAX_ITEMS`, les plus anciens partent.
fn upsert(items: &mut Vec<Value>, cut: &mut bool, mut next: Value) {
    let found = items.iter().rposition(|item| item["type"] == next["type"] && item["itemId"] == next["itemId"]);
    if let Some(index) = found {
        let previous = &items[index];
        if next["type"] == "text" {
            if next["whole"] != true {
                let joined = format!("{}{}", previous["content"].as_str().unwrap_or_default(), next["content"].as_str().unwrap_or_default());
                next["content"] = json!(joined);
                next["whole"] = previous["whole"].clone();
                next["cut"] = previous["cut"].clone();
            }
        } else {
            // La suite ne redonne pas toujours le détail reçu au début.
            for key in ["detail", "actions", "content"] {
                if next.get(key).is_none() && previous.get(key).is_some() {
                    next[key] = previous[key].clone();
                }
            }
        }
    }
    let limit = if next["type"] == "text" { MAX_TEXT } else { MAX_OUTPUT };
    if bound(&mut next, "content", limit) {
        next["cut"] = json!(true);
    }
    match found {
        Some(index) => items[index] = next,
        None => items.push(next),
    }
    if items.len() > MAX_ITEMS {
        items.drain(..items.len() - MAX_ITEMS);
        *cut = true;
    }
}

fn task_value(task: &AgentTask) -> Option<Value> {
    let mut value = serde_json::to_value(task).ok()?;
    bound(&mut value, "detail", MAX_TEXT);
    bound(&mut value, "result", MAX_TEXT);
    Some(value)
}

/// Retient ce qu’un événement de la session dit d’un sous-agent ; les autres ne concernent pas la base.
pub fn record(state: &Arc<AppState>, conversation: &str, event: &HarnessEvent) {
    let (task_id, task, item) = match event {
        HarnessEvent::Task(task) if task.kind == TaskKind::Agent => (&task.task_id, task_value(task), None),
        HarnessEvent::TaskActivity { task_id, activity } => {
            let Ok(mut item) = serde_json::to_value(activity) else { return };
            item["type"] = json!("activity");
            (task_id, None, Some(item))
        }
        HarnessEvent::TaskText { task_id, item_id, content, replace } => {
            let item = json!({ "type": "text", "itemId": item_id, "content": content, "whole": *replace == Some(true) });
            (task_id, None, Some(item))
        }
        _ => return,
    };
    let finished = matches!(event, HarnessEvent::Task(task) if task.status.finished());
    {
        let courses = courses(state);
        let Ok(mut waiting) = courses.waiting.lock() else { return };
        let entry = waiting.entry((conversation.to_owned(), task_id.clone())).or_default();
        if task.is_some() {
            entry.task = task;
        }
        if let Some(item) = item {
            upsert(&mut entry.items, &mut entry.cut, item);
        }
    }
    // La fin s’écrit tout de suite ; le reste, groupé.
    if finished {
        let state = state.clone();
        std::thread::spawn(move || flush_logged(&state));
    } else if !courses(state).planned.swap(true, Ordering::SeqCst) {
        let state = state.clone();
        std::thread::spawn(move || {
            std::thread::sleep(PAUSE);
            courses(&state).planned.store(false, Ordering::SeqCst);
            flush_logged(&state);
        });
    }
}

fn flush_logged(state: &AppState) {
    if let Err(error) = flush(state) {
        log::warn!("travaux des sous-agents non enregistrés : {}", error.message);
    }
}

/// Écrit tout ce qui attend. Un travail qu’on n’a pas pu écrire reste en attente.
pub fn flush(state: &AppState) -> AppResult<()> {
    let courses = courses(state);
    let _turn = courses.writing.lock().map_err(|_| unavailable())?;
    let taken: Vec<_> = courses.waiting.lock().map_err(|_| unavailable())?.drain().collect();
    let mut failure = None;
    for ((conversation, task_id), waiting) in taken {
        let written = state.app_db.lock().map_err(|_| unavailable()).and_then(|db| write(&db, &conversation, &task_id, &waiting));
        match written {
            Ok(true) => {}
            // Conversation pas encore enregistrée : un travail en cours attend la prochaine écriture, un travail fini
            // n’est pas gardé.
            Ok(false) if waiting.task.as_ref().is_some_and(|task| task["status"] != "running") => {}
            Ok(false) => put_back(state, conversation, task_id, waiting),
            Err(error) => {
                failure = Some(error);
                put_back(state, conversation, task_id, waiting);
            }
        }
    }
    failure.map_or(Ok(()), Err)
}

fn put_back(state: &AppState, conversation: String, task_id: String, mut older: Waiting) {
    let courses = courses(state);
    let Ok(mut waiting) = courses.waiting.lock() else { return };
    let key = (conversation, task_id);
    if let Some(newer) = waiting.remove(&key) {
        older.task = newer.task.or(older.task);
        older.cut |= newer.cut;
        for item in newer.items {
            upsert(&mut older.items, &mut older.cut, item);
        }
    }
    waiting.insert(key, older);
}

fn unavailable() -> AppError {
    AppError::new("Les travaux des sous-agents sont indisponibles.")
}

/// Faux : la conversation n’est pas enregistrée, rien n’est écrit.
fn write(db: &Connection, conversation: &str, task_id: &str, waiting: &Waiting) -> AppResult<bool> {
    if !store::conversation_saved(db, conversation)? {
        return Ok(false);
    }
    let known = store::known(db, conversation, task_id)?;
    let (task, mut items, mut cut) = match known {
        Some((task, items, cut)) => (serde_json::from_str::<Value>(&task).ok(), serde_json::from_str::<Vec<Value>>(&items)?, cut),
        None => (None, Vec::new(), false),
    };
    let Some(task) = waiting.task.clone().or(task) else { return Ok(true) };
    cut |= waiting.cut;
    for item in &waiting.items {
        upsert(&mut items, &mut cut, item.clone());
    }
    let status = task["status"].as_str().unwrap_or("running").to_owned();
    store::save(
        db,
        &store::Kept {
            conversation,
            task_id,
            status: &status,
            started_at: task["startedAt"].as_i64().unwrap_or(0),
            ended_at: task["endedAt"].as_i64(),
            updated_at: super::event::now_ms() as i64,
            task: task.to_string(),
            items: serde_json::to_string(&items)?,
            cut,
        },
    )?;
    if status != "running" {
        store::prune_finished(db, conversation, KEPT_FINISHED as i64)?;
    }
    Ok(true)
}

/// La conversation est supprimée : ses travaux partent avec elle.
pub fn forget(state: &AppState, conversation: &str) -> AppResult<()> {
    let courses = courses(state);
    let _turn = courses.writing.lock().map_err(|_| unavailable())?;
    courses.waiting.lock().map_err(|_| unavailable())?.retain(|(owner, _), _| owner != conversation);
    store::forget(&*state.app_db.lock().map_err(|_| unavailable())?, conversation)
}

/// Travaux d’une conversation, sans leur déroulé, du plus ancien au plus récent.
pub fn list(state: &AppState, conversation: &str) -> AppResult<Value> {
    flush(state)?;
    let db = state.app_db.lock().map_err(|_| unavailable())?;
    let tasks = store::tasks(&db, conversation)?;
    Ok(Value::Array(tasks.iter().filter_map(|task| serde_json::from_str(task).ok()).collect()))
}

/// Joint à la conversation lue ses travaux gardés (`savedTasks`), sans requête de plus de l’interface. Illisibles,
/// la conversation se lit quand même et le dit (`savedTasksError`). Ni l’un ni l’autre ne s’enregistre avec elle.
pub fn join(state: &AppState, conversation: &str, read: &mut Value) {
    if !read.is_object() {
        return;
    }
    match list(state, conversation) {
        Ok(Value::Array(tasks)) if tasks.is_empty() => {}
        Ok(tasks) => read["savedTasks"] = tasks,
        Err(error) => read["savedTasksError"] = json!(error.message),
    }
}

/// Déroulé d’un travail : `items` dans l’ordre, `cut` si le début est parti. Rien d’enregistré : un déroulé vide.
pub fn course(state: &AppState, conversation: &str, task_id: &str) -> AppResult<Value> {
    flush(state)?;
    let db = state.app_db.lock().map_err(|_| unavailable())?;
    let known = store::items(&db, conversation, task_id)?;
    let (items, cut) = match known {
        // Illisible : une erreur, jamais un déroulé vide.
        Some((items, cut)) => (serde_json::from_str::<Vec<Value>>(&items)?, cut),
        None => (Vec::new(), false),
    };
    Ok(json!({ "items": items, "cut": cut }))
}

#[cfg(test)]
mod tests {
    use super::super::event::{Activity, ActivityKind, ActivityStatus, TaskStatus};
    use super::*;
    use rusqlite::params;

    fn state(dir: &std::path::Path) -> Arc<AppState> {
        let state = AppState::new(dir).unwrap();
        save_conversation(&state, "c1");
        state
    }

    fn save_conversation(state: &AppState, id: &str) {
        state
            .app_db
            .lock()
            .unwrap()
            .execute("INSERT INTO conversations (id, space, updated_at, data) VALUES (?1, 'e', 'x', '{}')", params![id])
            .unwrap();
    }

    fn task(status: TaskStatus) -> HarnessEvent {
        let mut task = AgentTask::new("a1", TaskKind::Agent, "Relire");
        task.detail = Some("Lis a.txt".into());
        task.stoppable = true;
        if status.finished() {
            task.finish(status, None);
            task.result = Some("Fini.".into());
        }
        HarnessEvent::Task(task)
    }

    fn tool(id: &str, status: ActivityStatus, content: Option<&str>) -> HarnessEvent {
        let mut activity = Activity::new(id, ActivityKind::Command, "Commande", status).detail(Some("ls"));
        activity.content = content.map(str::to_owned);
        HarnessEvent::TaskActivity { task_id: "a1".into(), activity }
    }

    fn texts(course: &Value) -> Vec<String> {
        course["items"].as_array().unwrap().iter().map(|item| item["content"].as_str().or(item["itemId"].as_str()).unwrap().to_owned()).collect()
    }

    #[test]
    fn text_and_tools_are_kept_in_order_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let state = state(dir.path());
        record(&state, "c1", &task(TaskStatus::Running));
        record(&state, "c1", &HarnessEvent::task_text("a1", "m1", "Je ", false));
        record(&state, "c1", &HarnessEvent::task_text("a1", "m1", "lis.", false));
        record(&state, "c1", &tool("t1", ActivityStatus::Running, None));
        flush(&state).unwrap();
        // La suite arrive après une écriture : elle complète l’élément, sans le doubler.
        record(&state, "c1", &HarnessEvent::task_text("a1", "m1", " Puis", false));
        record(&state, "c1", &tool("t1", ActivityStatus::Completed, Some("a.txt")));
        record(&state, "c1", &HarnessEvent::task_text("a1", "m2", "Fi", false));
        record(&state, "c1", &HarnessEvent::task_text("a1", "m2", "Fini.", true));
        record(&state, "c1", &task(TaskStatus::Completed));
        let read = course(&state, "c1", "a1").unwrap();
        assert_eq!(texts(&read), ["Je lis. Puis", "a.txt", "Fini."]);
        assert_eq!((read["items"][1]["status"].as_str(), read["items"][1]["detail"].as_str()), (Some("completed"), Some("ls")));
        assert_eq!(read["cut"], false);
        let listed = list(&state, "c1").unwrap();
        assert_eq!((listed[0]["status"].as_str(), listed[0]["result"].as_str(), listed[0]["detail"].as_str()), (Some("completed"), Some("Fini."), Some("Lis a.txt")));
    }

    #[test]
    fn the_course_is_bounded_and_says_its_start_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let state = state(dir.path());
        record(&state, "c1", &task(TaskStatus::Running));
        for index in 0..MAX_ITEMS + 5 {
            record(&state, "c1", &HarnessEvent::task_text("a1", format!("m{index}"), format!("{index}"), true));
        }
        record(&state, "c1", &HarnessEvent::task_text("a1", "long", "é".repeat(MAX_TEXT + 10), true));
        let read = course(&state, "c1", "a1").unwrap();
        assert_eq!(read["items"].as_array().unwrap().len(), MAX_ITEMS);
        assert_eq!(read["cut"], true);
        let last = read["items"].as_array().unwrap().last().unwrap();
        assert_eq!((last["content"].as_str().unwrap().chars().count(), last["cut"].as_bool()), (MAX_TEXT, Some(true)));
    }

    #[test]
    fn nothing_is_kept_without_a_saved_conversation() {
        let dir = tempfile::tempdir().unwrap();
        let state = state(dir.path());
        record(&state, "absente", &task(TaskStatus::Running));
        record(&state, "absente", &HarnessEvent::task_text("a1", "m1", "Je lis.", true));
        flush(&state).unwrap();
        assert_eq!(list(&state, "absente").unwrap(), json!([]));
        // Enregistrée ensuite, elle reçoit ce qui attendait.
        save_conversation(&state, "absente");
        flush(&state).unwrap();
        assert_eq!(texts(&course(&state, "absente", "a1").unwrap()), ["Je lis."]);
    }

    #[test]
    fn an_interrupted_work_reads_as_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let state = state(dir.path());
        record(&state, "c1", &task(TaskStatus::Running));
        flush(&state).unwrap();
        drop(state);
        let state = AppState::new(dir.path()).unwrap();
        let listed = list(&state, "c1").unwrap();
        assert_eq!((listed[0]["status"].as_str(), listed[0]["stoppable"].as_bool()), (Some("stopped"), Some(false)));
        assert!(listed[0]["endedAt"].as_u64().is_some(), "{listed}");
    }

    #[tokio::test]
    async fn the_conversation_is_read_with_its_works() {
        let dir = tempfile::tempdir().unwrap();
        let state = state(dir.path());
        let get = || async {
            crate::agents::conversations::handle(&state, "conversations.get", &json!({ "id": "c1" })).await.unwrap().unwrap()
        };
        assert_eq!(get().await, json!({}));
        record(&state, "c1", &task(TaskStatus::Completed));
        assert_eq!(get().await["savedTasks"][0]["title"], "Relire");
        state.app_db.lock().unwrap().execute("DROP TABLE agent_tasks", []).unwrap();
        let read = get().await;
        assert!(read["savedTasksError"].is_string() && read.get("savedTasks").is_none(), "{read}");
    }

    #[test]
    fn works_leave_with_their_conversation_and_the_last_fifty_stay() {
        let dir = tempfile::tempdir().unwrap();
        let state = state(dir.path());
        save_conversation(&state, "c2");
        for index in 0..KEPT_FINISHED + 3 {
            let mut done = AgentTask::new(&format!("a{index}"), TaskKind::Agent, "Relire");
            done.finish(TaskStatus::Completed, Some(1000 + index as u64));
            record(&state, "c1", &HarnessEvent::Task(done.clone()));
            record(&state, "c2", &HarnessEvent::Task(done));
        }
        // Une commande n’est pas un travail de sous-agent.
        record(&state, "c1", &HarnessEvent::Task(AgentTask::new("sh", TaskKind::Command, "ls")));
        let kept = list(&state, "c1").unwrap();
        assert_eq!(kept.as_array().unwrap().len(), KEPT_FINISHED);
        assert!(!kept.to_string().contains("\"a2\"") && kept.to_string().contains("\"a3\"") && !kept.to_string().contains("\"sh\""));
        forget(&state, "c1").unwrap();
        assert_eq!(list(&state, "c1").unwrap(), json!([]));
        assert_eq!(list(&state, "c2").unwrap().as_array().unwrap().len(), KEPT_FINISHED);
    }
}
