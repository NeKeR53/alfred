//! Suivi en direct des réunions pour une page de module : les événements du cœur (`meetings:*`) sont gardés dans un
//! journal en mémoire, numérotés ; la page les lit par `meetings.watch` (attente longue, comme `channels.read`). Le
//! niveau sonore, très fréquent, n’est pas journalisé : seul le dernier de chaque réunion est gardé et rendu.

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::Notify;

use crate::kernel::state::AppState;

pub const CHANGED: &str = "meetings:changed";
pub const SEGMENT: &str = "meetings:segment";
pub const LEVEL: &str = "meetings:level";

/// Événements gardés : au-delà, les plus anciens sont oubliés et un lecteur en retard est prévenu (`lost`).
const KEPT: usize = 1_000;
/// Attente la plus longue d’une lecture.
pub const MAX_WAIT: Duration = Duration::from_secs(25);

#[derive(Default)]
struct Journal {
    seq: u64,
    /// Numéro du dernier événement oublié.
    dropped: u64,
    events: VecDeque<(u64, String, Value)>,
    levels: HashMap<String, Value>,
}

fn journal() -> &'static (Mutex<Journal>, Notify) {
    static JOURNAL: OnceLock<(Mutex<Journal>, Notify)> = OnceLock::new();
    // Le curseur commence à 1 : 0 reste « aucun passé », pour la première lecture.
    JOURNAL.get_or_init(|| (Mutex::new(Journal { seq: 1, ..Journal::default() }), Notify::new()))
}

/// Émet l’événement vers la coquille et le garde pour les pages.
pub fn emit(state: &AppState, name: &str, payload: Value) {
    {
        let (lock, _) = journal();
        let mut journal = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        journal.seq += 1;
        if name == LEVEL {
            if let Some(id) = payload["id"].as_str() {
                journal.levels.insert(id.to_string(), payload.clone());
            }
        } else {
            let seq = journal.seq;
            journal.events.push_back((seq, name.to_string(), payload.clone()));
            while journal.events.len() > KEPT {
                if let Some((seq, _, _)) = journal.events.pop_front() {
                    journal.dropped = seq;
                }
            }
        }
    }
    journal().1.notify_waiters();
    state.emit(name, payload);
}

/// Oublie le niveau d’une réunion qui ne s’enregistre plus.
pub fn forget_level(id: &str) {
    let (lock, _) = journal();
    lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).levels.remove(id);
}

/// Ce qui est venu après `after` ; `None` s’il n’y a rien de neuf et que `force` ne demande pas l’état quand même.
/// `after` à 0 : le curseur et les niveaux seulement, sans le passé.
fn read(after: u64, force: bool) -> Option<Value> {
    let journal = journal().0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if after == 0 {
        return Some(json!({ "cursor": journal.seq, "events": [], "levels": journal.levels, "lost": false }));
    }
    if journal.seq <= after && !force {
        return None;
    }
    let events: Vec<Value> = journal
        .events
        .iter()
        .filter(|(seq, _, _)| *seq > after)
        .map(|(_, name, payload)| json!({ "name": name.trim_start_matches("meetings:"), "payload": payload }))
        .collect();
    Some(json!({
        "cursor": journal.seq,
        "events": events,
        "levels": journal.levels,
        // Le lecteur a manqué des événements : il relit ce qu’il affiche.
        "lost": after < journal.dropped,
    }))
}

/// Événements après `after` (0 : aucun, seulement le curseur et les niveaux) ; attend au plus `wait` qu’il en arrive.
pub async fn watch(after: u64, wait: Duration) -> Value {
    let wait = wait.min(MAX_WAIT);
    let deadline = tokio::time::Instant::now() + wait;
    loop {
        let notified = journal().1.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if let Some(found) = read(after, false) {
            return found;
        }
        if tokio::time::timeout_at(deadline, notified).await.is_err() {
            return read(after, true).unwrap_or_default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_reader_waits_then_gets_what_came_after_its_cursor() {
        let root = tempfile::tempdir().unwrap();
        let state = AppState::new(root.path()).unwrap();
        let start = watch(0, Duration::ZERO).await["cursor"].as_u64().unwrap();
        let waiting = tokio::spawn(async move { watch(start, Duration::from_secs(5)).await });
        tokio::time::sleep(Duration::from_millis(50)).await;
        emit(&state, super::SEGMENT, json!({ "id": "r1", "segment": { "idx": 0, "text": "bonjour" } }));
        emit(&state, super::LEVEL, json!({ "id": "r1", "mic": 0.1, "elapsedMs": 100 }));
        // D’autres essais émettent dans le même journal : la lecture reprend jusqu’au passage attendu.
        let mut found = waiting.await.unwrap();
        loop {
            assert_eq!(found["lost"], false);
            let seen = found["events"].as_array().unwrap().iter().any(|event| event["name"] == "segment" && event["payload"]["id"] == "r1");
            if seen {
                break;
            }
            found = watch(found["cursor"].as_u64().unwrap(), Duration::from_secs(1)).await;
            assert!(!found["events"].as_array().unwrap().is_empty(), "passage jamais lu : {found}");
        }
        // Une lecture sans nouveauté rend la main à la fin de l’attente, avec le dernier niveau.
        let cursor = watch(0, Duration::ZERO).await["cursor"].as_u64().unwrap();
        let quiet = watch(cursor, Duration::from_millis(30)).await;
        // D’autres essais émettent dans le même journal : seul le niveau gardé est sûr ici.
        assert_eq!(quiet["levels"]["r1"]["mic"], 0.1);
        forget_level("r1");
    }
}
