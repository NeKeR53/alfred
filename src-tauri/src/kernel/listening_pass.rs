//! Le passage d’une automatisation « En continu » (A-35, `docs/automatisations.md`), vu par tout ce qu’il lance.
//!
//! Une écoute passe toute la journée, le plus souvent pour rien. Ses lignes de Journal sont donc retenues ici pendant
//! le passage, puis écrites s’il a agi ou échoué, et oubliées s’il était vide. Le même signal arrête ce qu’il a lancé :
//! la commande qui attend, la fonction, le script.
//!
//! Le passage suit la tâche ([`within`]). Ce qui revient au cœur par une autre porte (cadre d’une fonction TypeScript,
//! pont du SDK, commande d’un script gardé) le retrouve par son identifiant ([`of`]) ou l’emporte avec lui.

use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::Duration;

use rusqlite::Connection;
use serde_json::Value;

use crate::kernel::app_db::{self, JournalEntry};

/// Une ligne de Journal retenue, avec l’heure où elle aurait été écrite.
struct Line {
    at: String,
    space: String,
    kind: String,
    subject: String,
    status: String,
    duration_ms: Option<u64>,
    summary: String,
    detail: Option<Value>,
}

/// Lignes retenues au plus pour un passage : au-delà, les plus anciennes sont oubliées, comme au Journal.
const MAX_LINES: usize = 500;

pub struct ListeningPass {
    /// Celui de l’écoute, le même d’un passage à l’autre : le cadre de ses fonctions le garde.
    id: String,
    lines: Mutex<Vec<Line>>,
    /// Lu par les scripts lancés par le passage (`script_stop::with_stop`).
    stop: Arc<AtomicBool>,
    /// Programmes lancés par le passage et pas encore finis.
    programs: AtomicUsize,
}

tokio::task_local! {
    static CURRENT: Option<Arc<ListeningPass>>;
}

fn open() -> &'static Mutex<HashMap<String, Weak<ListeningPass>>> {
    static OPEN: OnceLock<Mutex<HashMap<String, Weak<ListeningPass>>>> = OnceLock::new();
    OPEN.get_or_init(Default::default)
}

/// Le passage d’écoute où tourne cette tâche.
pub fn current() -> Option<Arc<ListeningPass>> {
    CURRENT.try_with(Clone::clone).ok().flatten()
}

/// Le passage en cours de l’écoute `id`.
pub fn of(id: &str) -> Option<Arc<ListeningPass>> {
    open().lock().unwrap_or_else(PoisonError::into_inner).get(id)?.upgrade()
}

/// Mène `work` au nom de ce passage. Sans passage, `work` garde celui de la tâche.
pub async fn within<F: Future>(pass: Option<Arc<ListeningPass>>, work: F) -> F::Output {
    match pass {
        Some(pass) => crate::kernel::script_stop::with_stop(pass.stop.clone(), CURRENT.scope(Some(pass), work)).await,
        None => work.await,
    }
}

/// Retient la ligne si un passage d’écoute la fait ; `false` : elle s’écrit tout de suite.
pub fn hold(entry: &JournalEntry<'_>) -> bool {
    let Some(pass) = current() else { return false };
    let mut lines = pass.lines.lock().unwrap_or_else(PoisonError::into_inner);
    if lines.len() >= MAX_LINES {
        lines.remove(0);
    }
    lines.push(Line {
        at: app_db::now(),
        space: entry.space.to_string(),
        kind: entry.kind.to_string(),
        subject: entry.subject.to_string(),
        status: entry.status.to_string(),
        duration_ms: entry.duration_ms,
        summary: entry.summary.to_string(),
        detail: entry.detail.cloned(),
    });
    true
}

/// Un programme lancé par le passage : tant qu’il vit, l’arrêt l’attend.
pub struct Program(Option<Arc<ListeningPass>>);

pub fn program() -> Program {
    let pass = current();
    if let Some(pass) = &pass {
        pass.programs.fetch_add(1, Ordering::SeqCst);
    }
    Program(pass)
}

impl Drop for Program {
    fn drop(&mut self) {
        if let Some(pass) = &self.0 {
            pass.programs.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

impl ListeningPass {
    pub fn open(id: &str) -> Arc<Self> {
        let pass = Arc::new(Self { id: id.to_string(), lines: Mutex::default(), stop: Arc::default(), programs: AtomicUsize::new(0) });
        open().lock().unwrap_or_else(PoisonError::into_inner).insert(id.to_string(), Arc::downgrade(&pass));
        pass
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    /// Arrête tout ce que le passage a lancé.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    /// Attend la fin des programmes arrêtés, `limit` au plus.
    pub async fn ended(&self, limit: Duration) {
        let started = std::time::Instant::now();
        while self.programs.load(Ordering::SeqCst) > 0 && started.elapsed() < limit {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Le passage a-t-il fini quelque chose qui s’écrit ?
    pub fn has_lines(&self) -> bool {
        !self.lines.lock().unwrap_or_else(PoisonError::into_inner).is_empty()
    }

    /// Écrit les lignes retenues, chacune à son heure : le passage a agi ou échoué.
    pub fn write(&self, db: &Connection) {
        for line in std::mem::take(&mut *self.lines.lock().unwrap_or_else(PoisonError::into_inner)) {
            let entry = JournalEntry {
                space: &line.space,
                kind: &line.kind,
                subject: &line.subject,
                status: &line.status,
                duration_ms: line.duration_ms,
                summary: &line.summary,
                detail: line.detail.as_ref(),
            };
            if let Err(error) = app_db::record_journal_at(db, &entry, &line.at) {
                log::warn!("ligne d’une écoute non écrite au Journal : {}", error.message);
            }
        }
    }
}

impl Drop for ListeningPass {
    fn drop(&mut self) {
        let mut open = open().lock().unwrap_or_else(PoisonError::into_inner);
        // Le passage suivant a pu prendre la place.
        if open.get(&self.id).is_some_and(|known| known.strong_count() == 0) {
            open.remove(&self.id);
        }
    }
}
