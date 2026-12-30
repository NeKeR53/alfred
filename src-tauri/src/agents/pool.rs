//! Serveurs de harnais partagés entre les conversations, comme dans T3 Code (`opencode serve`, `codex app-server`) : la
//! première conversation en lance un, les suivantes l’empruntent, et il s’arrête `IDLE` après le dernier emprunt. Une
//! conversation s’ouvre ainsi sans attendre un démarrage.
//!
//! Deux conversations partagent un serveur si elles ont le même programme et les mêmes réglages de processus : une
//! conversation de page, qui ne voit pas les skills de l’utilisateur, a le sien. Ce qui est propre à une conversation
//! (jeton de la CLI `alfred`, règles d’autorisation, dossier) est donné à sa session, jamais au processus.

use std::collections::HashMap;
use std::future::Future;
use std::ops::Deref;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use crate::kernel::error::{AppError, AppResult};

/// Attente avant l’arrêt d’un serveur que plus aucune conversation n’emprunte.
const IDLE: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 30 });

/// Un serveur de harnais, tel que le pool le garde.
pub(super) trait Pooled: Send + Sync + 'static {
    /// Le processus s’est arrêté, ou on l’a arrêté.
    fn exited(&self) -> bool;
    /// Arrête le processus et tout ce qu’il a lancé.
    fn stop(&self);
}

/// Programme et réglages de processus.
pub(super) type Key = (PathBuf, Vec<String>);

struct Entry<S> {
    server: S,
    /// Emprunts en cours, et leur nombre depuis le lancement.
    borrowers: AtomicUsize,
    loans: AtomicU64,
}

/// Un réglage de processus : son serveur courant, et un seul démarrage à la fois.
struct Slot<S> {
    starting: tokio::sync::Mutex<()>,
    /// Ce verrou tient aussi le compte des emprunts.
    live: Mutex<Option<Arc<Entry<S>>>>,
}

pub(super) struct Pool<S> {
    slots: Mutex<HashMap<Key, Arc<Slot<S>>>>,
    /// Tous les serveurs lancés et encore tenus, courants ou retirés : la fermeture d’Alfred n’en oublie aucun.
    started: Mutex<Vec<Weak<Entry<S>>>>,
}

impl<S> Default for Pool<S> {
    fn default() -> Self {
        Self { slots: Mutex::default(), started: Mutex::default() }
    }
}

/// Emprunt d’un serveur : rendu quand il est abandonné (`Drop`).
pub(super) struct Lease<S: Pooled> {
    entry: Arc<Entry<S>>,
    slot: Arc<Slot<S>>,
    /// Le serveur tournait déjà : il peut dater d’avant un nouveau compte.
    pub reused: bool,
}

impl<S: Pooled> Deref for Lease<S> {
    type Target = S;
    fn deref(&self) -> &S {
        &self.entry.server
    }
}

impl<S: Pooled> Slot<S> {
    fn lend(self: &Arc<Self>, entry: &Arc<Entry<S>>, reused: bool) -> Lease<S> {
        entry.borrowers.fetch_add(1, Ordering::SeqCst);
        entry.loans.fetch_add(1, Ordering::SeqCst);
        Lease { entry: entry.clone(), slot: self.clone(), reused }
    }

    fn reuse(self: &Arc<Self>) -> Option<Lease<S>> {
        let mut live = self.live.lock().ok()?;
        if live.as_ref().is_some_and(|entry| entry.server.exited()) {
            *live = None;
        }
        live.as_ref().map(|entry| self.lend(entry, true))
    }

    /// Vrai si le serveur doit s’arrêter : aucun emprunt, et aucun depuis `loans`. Il n’est alors plus prêté.
    fn take_idle(&self, entry: &Arc<Entry<S>>, loans: u64) -> bool {
        let Ok(mut live) = self.live.lock() else { return false };
        if entry.borrowers.load(Ordering::SeqCst) > 0 || entry.loans.load(Ordering::SeqCst) != loans {
            return false;
        }
        if live.as_ref().is_some_and(|current| Arc::ptr_eq(current, entry)) {
            *live = None;
        }
        true
    }
}

impl<S: Pooled> Lease<S> {
    /// Les prochaines conversations lanceront un serveur neuf ; celles qui empruntent celui-ci le gardent.
    pub fn retire(&self) {
        if let Ok(mut live) = self.slot.live.lock() {
            if live.as_ref().is_some_and(|current| Arc::ptr_eq(current, &self.entry)) {
                *live = None;
            }
        }
    }
}

impl<S: Pooled> Drop for Lease<S> {
    fn drop(&mut self) {
        if self.entry.borrowers.fetch_sub(1, Ordering::SeqCst) > 1 {
            return;
        }
        let loans = self.entry.loans.load(Ordering::SeqCst);
        let (entry, slot) = (self.entry.clone(), self.slot.clone());
        // Un fil à part : un emprunt se rend aussi hors du runtime (fermeture d’Alfred).
        std::thread::spawn(move || {
            std::thread::sleep(IDLE);
            if slot.take_idle(&entry, loans) {
                entry.server.stop();
            }
        });
    }
}

fn poisoned() -> AppError {
    AppError::new("Le serveur du harnais ne répond pas.")
}

impl<S: Pooled> Pool<S> {
    /// Emprunte le serveur de `key`, et le lance par `start` s’il ne tourne pas.
    pub async fn borrow<F: Future<Output = AppResult<S>>>(&self, key: Key, start: impl FnOnce() -> F) -> AppResult<Lease<S>> {
        let slot = self.slots.lock().map_err(|_| poisoned())?.entry(key).or_insert_with(|| {
            Arc::new(Slot { starting: tokio::sync::Mutex::new(()), live: Mutex::new(None) })
        }).clone();
        let _starting = slot.starting.lock().await;
        if let Some(lease) = slot.reuse() {
            return Ok(lease);
        }
        let entry = Arc::new(Entry { server: start().await?, borrowers: AtomicUsize::new(0), loans: AtomicU64::new(0) });
        if let Ok(mut started) = self.started.lock() {
            started.retain(|known| known.strong_count() > 0);
            started.push(Arc::downgrade(&entry));
        }
        let mut live = slot.live.lock().map_err(|_| poisoned())?;
        *live = Some(entry.clone());
        Ok(slot.lend(&entry, false))
    }

    /// Serveurs en service, empruntés ou non.
    pub fn running(&self) -> Vec<impl Deref<Target = S>> {
        let known: Vec<Arc<Entry<S>>> =
            self.started.lock().map(|all| all.iter().filter_map(Weak::upgrade).collect()).unwrap_or_default();
        known.into_iter().filter(|entry| !entry.server.exited()).map(Running).collect()
    }

    /// Arrête tous les serveurs, empruntés ou non, à la fermeture d’Alfred.
    pub fn shutdown(&self) {
        let servers = self.running().into_iter().map(|server| -> Box<dyn FnOnce() + Send> { Box::new(move || server.stop()) });
        crate::platform::process_tree::all_at_once(servers.collect());
    }
}

struct Running<S>(Arc<Entry<S>>);

impl<S> Deref for Running<S> {
    type Target = S;
    fn deref(&self) -> &S {
        &self.0.server
    }
}
