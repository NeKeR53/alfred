//! Les tâches de la pastille sur l’exécuteur de l’application : elles partent de n’importe quel fil, même un fil
//! ordinaire (raccourci global, menu de l’icône).

use std::future::Future;

/// La tâche cède son fil d’exécution pendant un accès à la base ou au disque.
pub(in crate::pill) fn spawn<F>(future: F)
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    drop(tauri::async_runtime::spawn(crate::kernel::blocking::off_workers(future)));
}

/// Un travail qui peut attendre (base, disque, conversion), sur un fil à part.
pub(in crate::pill) fn aside(work: impl FnOnce() + Send + 'static) {
    drop(tauri::async_runtime::spawn_blocking(work));
}
