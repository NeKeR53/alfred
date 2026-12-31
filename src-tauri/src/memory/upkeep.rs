//! La boucle de fond, vue de ceux qui écrivent : ce qui la réveille, et ce qu’elle fait en ce moment.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

/// Ce que fait la boucle de fond, pour la page Mémoire.
#[derive(Debug, Clone, Default)]
pub(super) struct Status {
    pub(super) indexing: bool,
    pub(super) consolidating: bool,
    pub(super) indexed_at: Option<String>,
    pub(super) consolidated_at: Option<String>,
    pub(super) files: usize,
    pub(super) error: Option<String>,
    pub(super) semantic_error: Option<String>,
    pub(super) writer_error: Option<String>,
}

pub(super) struct Loop {
    pub(super) wake: tokio::sync::Notify,
    /// Consolidation demandée (bouton, ou réglage changé).
    pub(super) consolidate: AtomicBool,
    pub(super) status: Mutex<Status>,
}

pub(super) fn background() -> &'static Loop {
    static LOOP: OnceLock<Loop> = OnceLock::new();
    LOOP.get_or_init(|| Loop { wake: tokio::sync::Notify::new(), consolidate: AtomicBool::new(false), status: Mutex::new(Status::default()) })
}

pub(super) fn status() -> Status {
    background().status.lock().map(|status| status.clone()).unwrap_or_default()
}

pub(super) fn set_status(change: impl FnOnce(&mut Status)) {
    if let Ok(mut status) = background().status.lock() {
        change(&mut status);
    }
}

/// Des fichiers ont pu changer depuis la dernière mise à jour de l’index (vrai au démarrage : l’utilisateur a pu
/// modifier le dossier pendant qu’Alfred était fermé).
pub(super) static DIRTY: AtomicBool = AtomicBool::new(true);

/// Réveille la boucle de fond : l’index se met à jour.
pub fn kick() {
    DIRTY.store(true, Ordering::SeqCst);
    background().wake.notify_one();
}
