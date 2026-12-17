//! Photos de départ des tours de l’agent, sur le modèle de T3 Code (`CheckpointService`, `RunExecutionService`).
//!
//! La photo de fin du tour N sert de photo de départ au tour N+1 de la même conversation : seul le premier message
//! (ou celui dont la photo précédente manque) prend une photo neuve. La photo de départ a un budget de 5 s
//! (`BASELINE_CAPTURE_BUDGET_MS`), attente de la photo de fin précédente comprise : au-delà, le message part sans elle
//! et le tour ne pourra pas être annulé. Après deux dépassements dans un espace (`BASELINE_TIMEOUTS_BEFORE_SKIP`),
//! plus de photo de départ neuve ; une photo réussie, de départ ou de fin, remet le compte à zéro. Contrepartie, la
//! même que T3 Code : une modification faite à la main entre deux messages compte dans le tour suivant.
//!
//! Le budget vit ici, dans le cœur : l’interface n’a pas de minuterie (`tests/loadingContracts.test.ts`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use tokio::sync::watch;

use crate::error::{AppError, AppResult};

/// Attente maximale de la photo de départ, comme T3 Code et OneApp.
pub const BASELINE_CAPTURE_BUDGET_MS: u64 = 5000;
/// Dépassements du budget dans un espace au-delà desquels plus aucune photo de départ neuve n’est prise.
pub const BASELINE_TIMEOUTS_BEFORE_SKIP: u32 = 2;

/// Photo en cours (`None`), ou finie : l’arbre, ou `None` si elle a échoué ou si l’espace n’a pas de git.
type Outcome = Option<Option<String>>;

/// Photo de fin du dernier tour d’une conversation.
struct End {
    space: PathBuf,
    /// Tour qu’elle clôt : seul le tour qui le suit la reprend.
    turn: String,
    done: watch::Receiver<Outcome>,
    /// Un tour est parti sans l’attendre (budget dépassé) : son agent a pu écrire pendant cette photo.
    late: Arc<AtomicBool>,
}

#[derive(Default)]
struct Photos {
    ends: HashMap<String, End>,
    timeouts: HashMap<PathBuf, u32>,
}

fn photos() -> &'static Mutex<Photos> {
    static PHOTOS: OnceLock<Mutex<Photos>> = OnceLock::new();
    PHOTOS.get_or_init(Default::default)
}

fn note_timeout(space: &Path) {
    if let Ok(mut photos) = photos().lock() {
        *photos.timeouts.entry(space.to_path_buf()).or_default() += 1;
    }
}

fn note_success(space: &Path) {
    if let Ok(mut photos) = photos().lock() {
        photos.timeouts.remove(space);
    }
}

fn skipped(space: &Path) -> bool {
    photos()
        .lock()
        .map(|photos| photos.timeouts.get(space).copied().unwrap_or(0) >= BASELINE_TIMEOUTS_BEFORE_SKIP)
        .unwrap_or(false)
}

/// Photo de départ d’un tour.
#[derive(Debug, PartialEq, Eq)]
pub enum Start {
    /// L’arbre de départ. `waited` : attente de la photo de fin du tour précédent, quand elle a servi.
    Tree { tree: String, waited: Option<Duration> },
    /// L’espace n’est pas un dépôt git.
    NoGit,
    /// Budget dépassé : le message part sans photo.
    TimedOut { waited: Option<Duration> },
    /// Deux dépassements dans cet espace : plus de photo neuve.
    Skipped,
    Failed(String),
}

/// Photo de départ du tour qui suit `previous` dans `conversation`.
pub async fn start(space: &Path, conversation: &str, previous: Option<&str>) -> Start {
    start_with(space, conversation, previous, Duration::from_millis(BASELINE_CAPTURE_BUDGET_MS), crate::space_snapshots::take)
        .await
}

async fn start_with(
    space: &Path,
    conversation: &str,
    previous: Option<&str>,
    budget: Duration,
    take: fn(&Path) -> AppResult<Option<String>>,
) -> Start {
    let deadline = tokio::time::Instant::now() + budget;
    let reused = photos().lock().ok().and_then(|photos| {
        photos
            .ends
            .get(conversation)
            .filter(|end| end.space == space && previous == Some(end.turn.as_str()))
            .map(|end| (end.done.clone(), end.late.clone()))
    });
    let mut waited = None;
    if let Some((mut done, late)) = reused {
        let began = Instant::now();
        let outcome = tokio::time::timeout_at(deadline, async {
            done.wait_for(Option::is_some).await.map(|outcome| outcome.clone()).ok().flatten()
        })
        .await;
        waited = Some(began.elapsed());
        match outcome {
            Ok(Some(Some(tree))) => return Start::Tree { tree, waited },
            // Photo de fin en échec : une photo neuve la remplace.
            Ok(_) => {}
            Err(_) => {
                late.store(true, Ordering::SeqCst);
                note_timeout(space);
                return Start::TimedOut { waited };
            }
        }
    }
    if skipped(space) {
        return Start::Skipped;
    }
    let root = space.to_path_buf();
    let photo = tokio::task::spawn_blocking(move || take(&root));
    match tokio::time::timeout_at(deadline, photo).await {
        Ok(Ok(Ok(Some(tree)))) => {
            note_success(space);
            Start::Tree { tree, waited }
        }
        Ok(Ok(Ok(None))) => Start::NoGit,
        Ok(Ok(Err(error))) => Start::Failed(error.message),
        Ok(Err(error)) => Start::Failed(error.to_string()),
        // La photo continue sur son fil ; ce tour ne l’attend plus.
        Err(_) => {
            note_timeout(space);
            Start::TimedOut { waited }
        }
    }
}

/// Photo de fin du tour `turn` : elle devient la photo de départ du tour suivant de la conversation. Rend l’arbre
/// (`None` sans git), et `true` si un tour est parti sans l’attendre.
pub async fn end(space: &Path, conversation: &str, turn: &str) -> AppResult<(Option<String>, bool)> {
    end_with(space, conversation, turn, crate::space_snapshots::take).await
}

async fn end_with(
    space: &Path,
    conversation: &str,
    turn: &str,
    take: fn(&Path) -> AppResult<Option<String>>,
) -> AppResult<(Option<String>, bool)> {
    let (sender, done) = watch::channel(None);
    let late = Arc::new(AtomicBool::new(false));
    if let Ok(mut photos) = photos().lock() {
        let end = End { space: space.to_path_buf(), turn: turn.to_string(), done, late: late.clone() };
        photos.ends.insert(conversation.to_string(), end);
    }
    let root = space.to_path_buf();
    let result = tokio::task::spawn_blocking(move || take(&root))
        .await
        .map_err(|error| AppError::new(error.to_string()))
        .and_then(|result| result);
    let tree = result.as_ref().ok().cloned().flatten();
    // Une photo réussie remet à zéro les dépassements de l’espace, comme T3 Code.
    if tree.is_some() {
        note_success(space);
    }
    sender.send_replace(Some(tree));
    Ok((result?, late.load(Ordering::SeqCst)))
}

/// L’espace a été remis en arrière (annulation d’un tour) : aucune photo de fin ne dit plus son état.
pub fn forget(space: &Path) {
    if let Ok(mut photos) = photos().lock() {
        photos.ends.retain(|_, end| end.space != space);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    const BUDGET: Duration = Duration::from_millis(80);

    fn fast(_: &Path) -> AppResult<Option<String>> {
        Ok(Some("neuve".into()))
    }

    fn slow(_: &Path) -> AppResult<Option<String>> {
        std::thread::sleep(Duration::from_millis(400));
        Ok(Some("lente".into()))
    }

    /// Photos neuves prises, une par test : les tests tournent en parallèle.
    static FRESH: AtomicUsize = AtomicUsize::new(0);
    static FORGOTTEN: AtomicUsize = AtomicUsize::new(0);
    fn counted(_: &Path) -> AppResult<Option<String>> {
        FRESH.fetch_add(1, Ordering::SeqCst);
        Ok(Some("comptée".into()))
    }
    fn counted_after_undo(_: &Path) -> AppResult<Option<String>> {
        FORGOTTEN.fetch_add(1, Ordering::SeqCst);
        Ok(Some("après".into()))
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn le_tour_suivant_part_de_la_photo_de_fin_sans_nouvelle_photo() {
        let space = Path::new("/espace-suite");
        let (tree, late) = end_with(space, "c1", "t1", fast).await.unwrap();
        assert_eq!((tree.as_deref(), late), (Some("neuve"), false));
        let before = FRESH.load(Ordering::SeqCst);
        let start = start_with(space, "c1", Some("t1"), BUDGET, counted).await;
        assert!(matches!(start, Start::Tree { ref tree, waited: Some(_) } if tree == "neuve"), "{start:?}");
        assert_eq!(FRESH.load(Ordering::SeqCst), before, "aucune photo git neuve");
        // La fin d’un autre tour, ou d’un autre espace, ne sert pas : photo neuve.
        let start = start_with(space, "c1", Some("t0"), BUDGET, counted).await;
        assert_eq!(start, Start::Tree { tree: "comptée".into(), waited: None });
        let start = start_with(Path::new("/autre-espace"), "c1", Some("t1"), BUDGET, fast).await;
        assert_eq!(start, Start::Tree { tree: "neuve".into(), waited: None });
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn une_photo_lente_laisse_partir_le_message_au_budget_et_deux_depassements_arretent_les_photos() {
        let space = Path::new("/espace-lent");
        let began = Instant::now();
        assert_eq!(start_with(space, "l1", None, BUDGET, slow).await, Start::TimedOut { waited: None });
        let elapsed = began.elapsed();
        assert!(elapsed >= BUDGET && elapsed < Duration::from_millis(300), "{elapsed:?}");
        assert_eq!(start_with(space, "l2", None, BUDGET, slow).await, Start::TimedOut { waited: None });
        // Deux dépassements : plus de photo neuve, et rien n’attend.
        let began = Instant::now();
        assert_eq!(start_with(space, "l3", None, BUDGET, fast).await, Start::Skipped);
        assert!(began.elapsed() < Duration::from_millis(30));
        // Une photo de fin réussie remet le compte à zéro, comme T3 Code.
        end_with(space, "l1", "t1", fast).await.unwrap();
        assert_eq!(start_with(space, "l4", None, BUDGET, fast).await, Start::Tree { tree: "neuve".into(), waited: None });
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn une_photo_de_fin_trop_lente_ne_retient_pas_le_message_et_ne_vaut_plus_pour_son_tour() {
        let space = Path::new("/espace-fin-lente");
        let ending = tokio::spawn(async move { end_with(space, "f1", "t1", slow).await });
        tokio::time::sleep(Duration::from_millis(20)).await;
        let began = Instant::now();
        let start = start_with(space, "f1", Some("t1"), BUDGET, fast).await;
        assert!(matches!(start, Start::TimedOut { waited: Some(_) }), "{start:?}");
        assert!(began.elapsed() < Duration::from_millis(300));
        // Le tour suivant a pu écrire pendant la photo : elle le dit à son tour.
        let (tree, late) = ending.await.unwrap().unwrap();
        assert_eq!((tree.as_deref(), late), (Some("lente"), true));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn une_annulation_oublie_les_photos_de_fin_de_l_espace() {
        let space = Path::new("/espace-annule");
        end_with(space, "a1", "t1", fast).await.unwrap();
        forget(space);
        let start = start_with(space, "a1", Some("t1"), BUDGET, counted_after_undo).await;
        assert_eq!(start, Start::Tree { tree: "après".into(), waited: None });
        assert_eq!(FORGOTTEN.load(Ordering::SeqCst), 1);
    }
}
