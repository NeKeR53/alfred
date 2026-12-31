//! L’exécuteur de l’application : une tâche y vit même lancée hors d’un runtime (fermeture d’Alfred, fil ordinaire).

use std::future::Future;

pub(in crate::agents) fn spawn(future: impl Future<Output = ()> + Send + 'static) {
    drop(tauri::async_runtime::spawn(future));
}
