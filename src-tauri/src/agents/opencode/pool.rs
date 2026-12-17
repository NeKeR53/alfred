//! Serveurs `opencode serve` partagés entre les conversations, comme dans T3 Code : la première conversation en lance
//! un, les suivantes l’empruntent, et il s’arrête `IDLE` après le dernier emprunt. Une conversation s’ouvre ainsi sans
//! attendre un démarrage ni le chargement des fournisseurs.
//!
//! Deux conversations partagent un serveur si elles ont les mêmes réglages de processus (`flags`) : une conversation de
//! page, qui ne voit pas les skills de l’utilisateur, a le sien. Ce qui est propre à une conversation (jeton de la CLI
//! `alfred`, règles d’autorisation, dossier) est donné à sa session, jamais au processus.

use std::collections::HashMap;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use super::server::Server;
use crate::error::AppResult;

/// Attente avant l’arrêt d’un serveur que plus aucune conversation n’emprunte.
const IDLE: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 30 });

type Flags = Vec<&'static str>;

/// Un réglage de processus : son serveur courant, et un seul démarrage à la fois.
#[derive(Default)]
struct Slot {
    starting: tokio::sync::Mutex<()>,
    /// Ce verrou tient aussi le compte des emprunts (`Server::borrowers`).
    live: Mutex<Option<Arc<Server>>>,
}

type Slots = Mutex<HashMap<(PathBuf, Flags), Arc<Slot>>>;

fn slots() -> &'static Slots {
    static SLOTS: OnceLock<Slots> = OnceLock::new();
    SLOTS.get_or_init(Mutex::default)
}

/// Tous les serveurs lancés et encore tenus, courants ou retirés : la fermeture d’Alfred n’en oublie aucun.
fn started() -> &'static Mutex<Vec<Weak<Server>>> {
    static STARTED: OnceLock<Mutex<Vec<Weak<Server>>>> = OnceLock::new();
    STARTED.get_or_init(Mutex::default)
}

/// Emprunt d’un serveur : rendu quand il est abandonné (`Drop`).
pub(super) struct Lease {
    server: Arc<Server>,
    slot: Arc<Slot>,
    /// Le serveur tournait déjà : sa liste de modèles peut dater d’avant un nouveau compte.
    pub reused: bool,
}

impl Deref for Lease {
    type Target = Server;
    fn deref(&self) -> &Server {
        &self.server
    }
}

impl Slot {
    fn lend(self: &Arc<Self>, server: &Arc<Server>, reused: bool) -> Lease {
        server.borrowers.fetch_add(1, Ordering::SeqCst);
        server.loans.fetch_add(1, Ordering::SeqCst);
        Lease { server: server.clone(), slot: self.clone(), reused }
    }

    fn reuse(self: &Arc<Self>) -> Option<Lease> {
        let mut live = self.live.lock().ok()?;
        if live.as_ref().is_some_and(|server| server.exited()) {
            *live = None;
        }
        live.as_ref().map(|server| self.lend(server, true))
    }

    /// Vrai si le serveur doit s’arrêter : aucun emprunt, et aucun depuis `loans`. Il n’est alors plus prêté.
    fn take_idle(&self, server: &Arc<Server>, loans: u64) -> bool {
        let Ok(mut live) = self.live.lock() else { return false };
        if server.borrowers.load(Ordering::SeqCst) > 0 || server.loans.load(Ordering::SeqCst) != loans {
            return false;
        }
        if live.as_ref().is_some_and(|current| Arc::ptr_eq(current, server)) {
            *live = None;
        }
        true
    }
}

impl Lease {
    /// Les prochaines conversations lanceront un serveur neuf ; celles qui empruntent celui-ci le gardent.
    pub fn retire(&self) {
        if let Ok(mut live) = self.slot.live.lock() {
            if live.as_ref().is_some_and(|current| Arc::ptr_eq(current, &self.server)) {
                *live = None;
            }
        }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if self.server.borrowers.fetch_sub(1, Ordering::SeqCst) > 1 {
            return;
        }
        let loans = self.server.loans.load(Ordering::SeqCst);
        let (server, slot) = (self.server.clone(), self.slot.clone());
        // Un fil à part : un emprunt se rend aussi hors du runtime (fermeture d’Alfred).
        std::thread::spawn(move || {
            std::thread::sleep(IDLE);
            if slot.take_idle(&server, loans) {
                server.stop();
            }
        });
    }
}

/// Emprunte le serveur de ces réglages, et le lance s’il ne tourne pas. `dir` : son dossier à lui, stable ; chaque
/// session donne le sien à sa création.
pub(super) async fn borrow(program: &Path, dir: &Path, flags: Flags) -> AppResult<Lease> {
    let slot = slots()
        .lock()
        .map_err(|_| super::server::unavailable())?
        .entry((program.to_owned(), flags.clone()))
        .or_default()
        .clone();
    let _starting = slot.starting.lock().await;
    if let Some(lease) = slot.reuse() {
        return Ok(lease);
    }
    tokio::fs::create_dir_all(dir).await?;
    let env = flags.into_iter().map(|flag| (flag, "1".to_string())).collect();
    let server = Arc::new(Server::start(program, &dir.to_string_lossy(), env).await?);
    if let Ok(mut started) = started().lock() {
        started.retain(|known| known.strong_count() > 0);
        started.push(Arc::downgrade(&server));
    }
    let mut live = slot.live.lock().map_err(|_| super::server::unavailable())?;
    *live = Some(server.clone());
    Ok(slot.lend(&server, false))
}

fn running() -> Vec<Arc<Server>> {
    let known: Vec<Arc<Server>> = started().lock().map(|all| all.iter().filter_map(Weak::upgrade).collect()).unwrap_or_default();
    known.into_iter().filter(|server| !server.exited()).collect()
}

/// Arrête tous les serveurs, empruntés ou non, à la fermeture d’Alfred.
pub(super) fn shutdown() {
    for server in running() {
        server.stop();
    }
}

/// Adresses des serveurs en service (essais).
#[cfg(test)]
pub fn addresses() -> Vec<String> {
    running().iter().map(|server| server.base_url.clone()).collect()
}
