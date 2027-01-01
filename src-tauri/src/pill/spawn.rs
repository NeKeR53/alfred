//! L’état d’Alfred qui tourne, et les tâches de fond de la pastille.

use std::sync::Arc;

use super::adapters::tasks;
use crate::kernel::state::AppState;

pub(crate) fn shared() -> Option<Arc<AppState>> {
    AppState::running()
}

/// Tâche de fond de la pastille. Elle part de n’importe quel fil (raccourci global, menu de l’icône) et cède son fil
/// d’exécution pendant un accès à la base ou au disque (`blocking::off_workers`).
pub(crate) fn background<F>(future: F)
where
    F: std::future::Future + Send + 'static,
    F::Output: Send + 'static,
{
    tasks::spawn(future);
}
