//! Travaux des sous-agents gardés sur le poste (AP-142) : la tâche (titre, mission, état, compte rendu) et son
//! déroulé (texte et outils, dans l’ordre d’arrivée), dans une table à part de la base d’Alfred. Rien n’est écrit pour
//! une conversation qui n’est pas enregistrée, et tout part avec elle. L’écriture est groupée : une fois toutes les
//! `PAUSE` pendant le travail, puis à sa fin, sur un fil à part.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use super::event::{AgentTask, HarnessEvent, TaskKind};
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
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS agent_tasks (
           conversation TEXT NOT NULL, task_id TEXT NOT NULL, status TEXT NOT NULL,
           started_at INTEGER NOT NULL, ended_at INTEGER, updated_at INTEGER NOT NULL,
           task TEXT NOT NULL, items TEXT NOT NULL, cut INTEGER NOT NULL,
           PRIMARY KEY (conversation, task_id));",
    )?;
    Ok(())
}

/// À l’ouverture d’Alfred, un travail resté « en cours » est arrêté : son processus est parti avec l’instance d’avant.
pub fn interrupt(db: &Connection) -> AppResult<()> {
    db.execute(
        "UPDATE agent_tasks SET status = 'stopped', ended_at = updated_at,
           task = json_set(task, '$.status', 'stopped', '$.endedAt', updated_at, '$.stoppable', json('false'))
         WHERE status = 'running'",
        [],
    )?;
    Ok(())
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
    let saved = db.prepare("SELECT 1 FROM conversations WHERE id = ?1")?.exists(params![conversation])?;
    if !saved {
        return Ok(false);
    }
    let known: Option<(String, String, bool)> = db
        .query_row(
            "SELECT task, items, cut FROM agent_tasks WHERE conversation = ?1 AND task_id = ?2",
            params![conversation, task_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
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
    db.execute(
        "INSERT INTO agent_tasks (conversation, task_id, status, started_at, ended_at, updated_at, task, items, cut)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT (conversation, task_id) DO UPDATE SET status = excluded.status, started_at = excluded.started_at,
           ended_at = excluded.ended_at, updated_at = excluded.updated_at, task = excluded.task, items = excluded.items, cut = excluded.cut",
        params![
            conversation,
            task_id,
            status,
            task["startedAt"].as_i64().unwrap_or(0),
            task["endedAt"].as_i64(),
            super::event::now_ms() as i64,
            task.to_string(),
            serde_json::to_string(&items)?,
            cut,
        ],
    )?;
    if status != "running" {
        db.execute(
            "DELETE FROM agent_tasks WHERE conversation = ?1 AND status != 'running' AND task_id NOT IN (
               SELECT task_id FROM agent_tasks WHERE conversation = ?1 AND status != 'running' ORDER BY ended_at DESC, rowid DESC LIMIT ?2)",
            params![conversation, KEPT_FINISHED as i64],
        )?;
    }
    Ok(true)
}

/// La conversation est supprimée : ses travaux partent avec elle.
pub fn forget(state: &AppState, conversation: &str) -> AppResult<()> {
    let courses = courses(state);
    let _turn = courses.writing.lock().map_err(|_| unavailable())?;
    courses.waiting.lock().map_err(|_| unavailable())?.retain(|(owner, _), _| owner != conversation);
    state.app_db.lock().map_err(|_| unavailable())?.execute("DELETE FROM agent_tasks WHERE conversation = ?1", params![conversation])?;
    Ok(())
}

/// Travaux d’une conversation, sans leur déroulé, du plus ancien au plus récent.
pub fn list(state: &AppState, conversation: &str) -> AppResult<Value> {
    flush(state)?;
    let db = state.app_db.lock().map_err(|_| unavailable())?;
    let mut statement = db.prepare("SELECT task FROM agent_tasks WHERE conversation = ?1 ORDER BY started_at, rowid")?;
    let tasks = statement.query_map(params![conversation], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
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
    let known: Option<(String, bool)> = db
        .query_row(
            "SELECT items, cut FROM agent_tasks WHERE conversation = ?1 AND task_id = ?2",
            params![conversation, task_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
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
