//! Travail bloquant (disque, git, processus, SQLite, compilation) hors des fils d’exécution asynchrones.
//!
//! Tokio n’a que quelques fils d’exécution (un par cœur). Un fil occupé par une lecture du disque ou un git n’avance
//! plus aucune autre commande : quelques commandes lentes suffisaient à figer toutes les pages. [`off_workers`] cède
//! donc le fil d’exécution pendant chaque étape d’un futur : le travail bloquant n’arrête plus que sa commande, et une
//! attente (`await`) ne tient aucun fil.
//!
//! Passent par ici : toutes les commandes (`dispatch`), les routes HTTP locales (`server::routes`) et les boucles de
//! fond ([`spawn`]). Un long travail (calcul, gros fichier, réseau synchrone) reste mieux dans `spawn_blocking`, que
//! l’on peut borner et attendre.

use std::future::Future;
use std::pin::pin;
use std::sync::Arc;

use tokio::runtime::{Handle, RuntimeFlavor};

use crate::kernel::error::{AppError, AppResult};

/// Exécute `work` en cédant le fil d’exécution courant aux autres tâches. Hors d’un runtime à plusieurs fils (tests à
/// un fil, fil ordinaire), `work` s’exécute simplement sur place.
pub fn run<T>(work: impl FnOnce() -> T) -> T {
    match Handle::try_current().map(|handle| handle.runtime_flavor()) {
        Ok(RuntimeFlavor::MultiThread) => tokio::task::block_in_place(work),
        _ => work(),
    }
}

/// Mène `future` à son terme sans jamais occuper un fil d’exécution pendant son travail bloquant.
pub async fn off_workers<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    std::future::poll_fn(move |context| run(|| future.as_mut().poll(context))).await
}

/// `tokio::spawn` pour une tâche de fond qui lit le disque, SQLite ou git. Appelable aussi hors du runtime (fil
/// ordinaire, raccourci global, démarrage) : la tâche part alors sur celui de l’application, au lieu de paniquer.
pub fn spawn<F>(future: F) -> tokio::task::JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    match Handle::try_current() {
        Ok(handle) => handle.spawn(off_workers(future)),
        Err(_) => tauri::async_runtime::handle()
            .inner()
            .spawn(off_workers(future)),
    }
}

/// Un travail qui peut attendre longtemps (disque, base, trousseau qui demande l’accord de l’utilisateur) part sur un fil
/// à lui, pour ne pas figer le reste d’Alfred.
pub async fn blocking<T: Send + 'static>(work: impl FnOnce() -> AppResult<T> + Send + 'static) -> AppResult<T> {
    tokio::task::spawn_blocking(work).await.unwrap_or_else(|_| Err(AppError::new("Le coffre n’a pas répondu.")))
}

/// Rassemble des annonces en rafale : la première part tout de suite, les suivantes au plus une fois par `every`, et
/// la dernière part toujours. Une rafale de mille fichiers ne fait pas relire mille fois l’espace, et un dossier qui
/// n’est jamais au calme est annoncé quand même.
pub struct Coalesced {
    pending: std::sync::mpsc::SyncSender<()>,
}

impl Coalesced {
    pub fn new(every: std::time::Duration, announce: impl Fn() + Send + 'static) -> Self {
        // Une seule place : une annonce déjà en attente couvre les suivantes.
        let (pending, received) = std::sync::mpsc::sync_channel::<()>(1);
        std::thread::spawn(move || {
            while received.recv().is_ok() {
                announce();
                std::thread::sleep(every);
            }
        });
        Self { pending }
    }

    pub fn notify(&self) {
        let _ = self.pending.try_send(());
    }
}

/// Un verrou par clé (un dépôt, un clone) : deux éléments différents ne s’attendent jamais.
#[derive(Default)]
pub struct Keyed<L: Default> {
    all: std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, Arc<L>>>,
}

impl<L: Default> Keyed<L> {
    pub fn of(&self, dir: &std::path::Path) -> Arc<L> {
        self.all
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .entry(dir.to_path_buf())
            .or_default()
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// Deux fils d’exécution, quatre tâches bloquées une seconde : une tâche légère passe quand même tout de suite.
    /// D’une rafale partent le début, la fin, et peu entre les deux.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn blocking_work_never_holds_the_workers_and_bursts_are_coalesced() {
        let started = Instant::now();
        let slow: Vec<_> = (0..4)
            .map(|_| spawn(async { std::thread::sleep(Duration::from_secs(1)) }))
            .collect();
        tokio::time::sleep(Duration::from_millis(50)).await;
        tokio::spawn(async {}).await.unwrap();
        assert!(
            started.elapsed() < Duration::from_millis(600),
            "tâche légère en {:?}",
            started.elapsed()
        );
        for task in slow {
            task.await.unwrap();
        }

        let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = count.clone();
        let burst = Coalesced::new(Duration::from_millis(50), move || {
            seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        for _ in 0..1_000 {
            burst.notify();
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
        let first = count.load(std::sync::atomic::Ordering::SeqCst);
        assert!(
            (1..=3).contains(&first),
            "{first} annonces pour mille changements"
        );
        burst.notify();
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(
            count.load(std::sync::atomic::Ordering::SeqCst),
            first + 1,
            "un changement isolé est annoncé"
        );
    }

    /// Le téléchargement du modèle de l’aiguilleur part d’un fil ordinaire (2026-12-22 : Alfred plantait 20 s après son
    /// ouverture).
    #[test]
    fn a_background_task_starts_from_an_ordinary_thread() {
        let (done, received) = std::sync::mpsc::channel();
        std::thread::spawn(move || drop(spawn(async move { done.send(7).unwrap() })))
            .join()
            .unwrap();
        assert_eq!(received.recv_timeout(Duration::from_secs(10)).unwrap(), 7);
    }

    /// À un seul fil d’exécution (la plupart des tests), tout s’exécute sur place, sans erreur.
    #[tokio::test]
    async fn a_single_thread_runtime_runs_in_place() {
        assert_eq!(off_workers(async { run(|| 2) }).await, 2);
    }
}
