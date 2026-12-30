//! L’arrêt demandé pour ce qu’une tâche exécute : posé par qui la lance (passage, planification), lu par `scripts::run`.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

tokio::task_local! {
    /// Arrêt demandé par l’utilisateur pour ce que cette tâche exécute : vrai, le script en cours est arrêté, et aucun
    /// autre ne part (`with_stop`).
    static STOP: Arc<AtomicBool>;
}

/// Exécute `work` ; dès que `stop` est vrai, le script qu’il a lancé est arrêté, avec tout ce que ce script a lancé.
pub async fn with_stop<F: std::future::Future>(stop: Arc<AtomicBool>, work: F) -> F::Output {
    STOP.scope(stop, work).await
}

/// L’arrêt posé sur la tâche en cours.
pub fn asked() -> Option<Arc<AtomicBool>> {
    STOP.try_with(Clone::clone).ok()
}
