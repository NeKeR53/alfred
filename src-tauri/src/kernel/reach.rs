//! Un dossier répond-il ? Lecture du disque bornée, pour les dossiers donnés aux agents (AP-123,
//! `docs/agents-et-pastille.md`).
//!
//! Un partage réseau éteint ne répond pas pendant une minute ou plus. Chaque dossier se cherche donc sur son propre fil, et
//! qui le demande n’attend qu’un temps donné. Le même dossier demandé deux fois n’a qu’une recherche : la deuxième demande
//! n’attend pas de nouveau.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Temps laissé à un dossier que l’on montre ou que l’on ajoute.
pub const SHOWN: Duration = Duration::from_secs(3);
/// Temps laissé à l’ouverture d’une session : un dossier du poste répond en quelques millisecondes.
pub const OPENED: Duration = Duration::from_secs(1);
/// Une réponse tardive sert encore ce temps : un partage lent entre dans la session suivante.
const KEPT: Duration = Duration::from_secs(600);

/// Le plus long début existant de `path`, liens résolus.
pub fn real_prefix(path: &Path) -> PathBuf {
    let mut existing = path;
    while std::fs::symlink_metadata(existing).is_err() {
        match existing.parent() {
            Some(parent) => existing = parent,
            None => break,
        }
    }
    existing.canonicalize().unwrap_or_else(|_| existing.to_path_buf())
}

#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// Il existe : son vrai chemin, liens suivis, s’il est un dossier, et ce que le système y permet.
    Found { real: PathBuf, dir: bool, read: bool, write: bool },
    Absent,
    /// Le système refuse même de dire ce qu’il est.
    Refused,
    /// Pas de réponse à temps.
    Silent,
}

impl Answer {
    pub fn is_dir(&self) -> bool {
        matches!(self, Answer::Found { dir: true, .. })
    }
}

type Late = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct State {
    answer: Option<Answer>,
    /// À prévenir si le dossier répond après que quelqu’un a cessé d’attendre ; une fois par nom.
    late: HashMap<String, Late>,
}

struct Search {
    since: Instant,
    state: Mutex<State>,
    answered: Condvar,
}

static SEARCHES: Mutex<Option<HashMap<PathBuf, Arc<Search>>>> = Mutex::new(None);
static LATE: Mutex<Option<HashMap<PathBuf, (Instant, Answer)>>> = Mutex::new(None);

fn held<T>(lock: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

fn look(path: &Path) -> Answer {
    #[cfg(test)]
    testing::pause(path);
    let metadata = match std::fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return Answer::Refused,
        Err(_) => return Answer::Absent,
    };
    // Un lecteur monté par certains logiciels se lit sans savoir dire son vrai chemin.
    let real = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let read = !metadata.is_dir() || std::fs::read_dir(path).is_ok();
    Answer::Found { real, dir: metadata.is_dir(), read, write: writes(path) }
}

/// Le système laisse-t-il Alfred, donc ses agents, écrire dans ce dossier ?
#[cfg(unix)]
fn writes(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return false };
    // SAFETY : chaîne terminée par un zéro, lue seulement.
    unsafe { libc::access(path.as_ptr(), libc::W_OK) == 0 }
}

/// Windows ne le dit pas sans écrire : le harnais l’apprendra en écrivant.
#[cfg(not(unix))]
fn writes(_path: &Path) -> bool {
    true
}

/// La recherche en cours pour ce dossier, ou une nouvelle.
fn search(path: &Path) -> Arc<Search> {
    let mut searches = held(&SEARCHES);
    let searches = searches.get_or_insert_with(HashMap::new);
    if let Some(running) = searches.get(path) {
        return running.clone();
    }
    let started = Arc::new(Search { since: Instant::now(), state: Mutex::default(), answered: Condvar::new() });
    searches.insert(path.to_path_buf(), started.clone());
    let (search, path) = (started.clone(), path.to_path_buf());
    std::thread::spawn(move || {
        let answer = look(&path);
        if let Some(searches) = held(&SEARCHES).as_mut() {
            searches.remove(&path);
        }
        let late = {
            let mut state = held(&search.state);
            state.answer = Some(answer.clone());
            std::mem::take(&mut state.late)
        };
        search.answered.notify_all();
        if !late.is_empty() && answer.is_dir() {
            held(&LATE).get_or_insert_with(HashMap::new).insert(path, (Instant::now(), answer));
            late.into_values().for_each(|tell| tell());
        }
    });
    started
}

/// Attend la réponse jusqu’à `wait` après le début de la recherche. `late` : prévenu si elle arrive ensuite.
fn answer_of(search: &Search, wait: Duration, late: Option<(&str, Late)>) -> Answer {
    let left = wait.saturating_sub(search.since.elapsed());
    let state = held(&search.state);
    let (mut state, _) = search.answered.wait_timeout_while(state, left, |state| state.answer.is_none()).unwrap_or_else(PoisonError::into_inner);
    if let Some(answer) = &state.answer {
        return answer.clone();
    }
    if let Some((name, tell)) = late {
        state.late.entry(name.to_string()).or_insert(tell);
    }
    Answer::Silent
}

/// Ces dossiers répondent-ils avant `wait` ? Cherchés ensemble : dix partages muets ne coûtent pas plus qu’un seul.
pub fn answers(paths: &[&Path], wait: Duration) -> Vec<Answer> {
    let searches: Vec<Arc<Search>> = paths.iter().map(|path| search(path)).collect();
    searches.iter().map(|search| answer_of(search, wait, None)).collect()
}

pub fn answer(path: &Path, wait: Duration) -> Answer {
    answer_of(&search(path), wait, None)
}

/// Comme `answers`, pour ouvrir une session. Un dossier lent qui a répondu il y a peu compte comme présent. Un dossier
/// muet qui finit par répondre appelle `late`, une fois par `name`.
pub fn opened(paths: &[&Path], name: &str, late: impl Fn() + Clone + Send + 'static) -> Vec<Answer> {
    let searches: Vec<Arc<Search>> = paths.iter().map(|path| search(path)).collect();
    let recent = |path: &Path| {
        let kept = held(&LATE);
        kept.as_ref().and_then(|kept| kept.get(path)).filter(|(at, _)| at.elapsed() < KEPT).map(|(_, answer)| answer.clone())
    };
    let one = |(search, path): (&Arc<Search>, &&Path)| match recent(path) {
        Some(known) => match answer_of(search, OPENED, None) {
            Answer::Silent => known,
            answer => answer,
        },
        None => {
            let late = late.clone();
            answer_of(search, OPENED, Some((name, Box::new(move || late()))))
        }
    };
    searches.iter().zip(paths).map(one).collect()
}

/// Chemin d’un partage écrit en entier : `\\serveur\partage`, ou la forme longue de Windows.
fn unc(text: &str) -> bool {
    text.starts_with(r"\\?\UNC\") || (text.starts_with(r"\\") && !text.starts_with(r"\\?\") && !text.starts_with(r"\\.\"))
}

/// Dossier sur un partage réseau de Windows : son chemin entier, ou la lettre d’un lecteur réseau.
#[cfg(windows)]
pub fn network(path: &Path) -> bool {
    let text = path.to_string_lossy();
    if unc(&text) {
        return true;
    }
    let letter = text.trim_start_matches(r"\\?\");
    let Some(drive) = letter.get(..2).filter(|drive| drive.ends_with(':')) else { return false };
    let root: Vec<u16> = format!("{drive}\\").encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY : chaîne terminée par un zéro, lue seulement.
    let kind = unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(root.as_ptr()) };
    // DRIVE_REMOTE (4) : windows-sys ne l’exporte pas dans `Storage::FileSystem`.
    kind == 4
}

#[cfg(not(windows))]
pub fn network(path: &Path) -> bool {
    unc(&path.to_string_lossy())
}

#[cfg(test)]
pub mod testing {
    use super::*;

    static SLOW: Mutex<Vec<(PathBuf, Duration)>> = Mutex::new(Vec::new());

    /// Ce dossier, et ce qu’il contient, répond après ce temps, comme un partage lent ou éteint.
    pub fn slow(path: &Path, after: Duration) {
        let mut slow = held(&SLOW);
        slow.retain(|(known, _)| known != path);
        slow.push((path.to_path_buf(), after));
    }

    pub(super) fn pause(path: &Path) {
        let after = held(&SLOW).iter().find(|(slow, _)| path.starts_with(slow)).map(|(_, after)| *after);
        if let Some(after) = after {
            std::thread::sleep(after);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn a_share_is_told_by_its_path() {
        for share in [r"\\serveur\Commun", r"\\serveur\Commun\Factures", r"\\?\UNC\serveur\Commun"] {
            assert!(network(Path::new(share)), "{share}");
        }
        for local in [r"C:\Users\a", r"\\?\C:\Users\a", r"\\.\pipe\alfred", "/Users/a"] {
            assert!(!unc(local), "{local}");
        }
    }

    /// Dix partages éteints coûtent une seule attente ; les demander de nouveau n’en coûte aucune. Le dossier du poste
    /// demandé avec eux répond.
    #[test]
    fn silent_shares_cost_one_wait_together() {
        let dir = tempfile::tempdir().unwrap();
        let share = dir.path().join("partage");
        testing::slow(&share, Duration::from_secs(20));
        let silent: Vec<PathBuf> = (0..10).map(|index| share.join(index.to_string())).collect();
        let mut paths: Vec<&Path> = silent.iter().map(PathBuf::as_path).collect();
        paths.push(dir.path());
        let start = Instant::now();
        let found = answers(&paths, Duration::from_millis(400));
        assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
        assert!(found[..10].iter().all(|answer| *answer == Answer::Silent) && found[10].is_dir());
        let again = Instant::now();
        assert_eq!(answer(&silent[0], Duration::from_millis(400)), Answer::Silent);
        assert!(again.elapsed() < Duration::from_millis(200), "{:?}", again.elapsed());
    }

    /// Un partage lent manque la première ouverture, prévient une fois quand il répond, puis entre dans la suivante.
    #[test]
    fn a_slow_share_joins_the_next_opening() {
        let dir = tempfile::tempdir().unwrap();
        testing::slow(dir.path(), OPENED + Duration::from_millis(600));
        static TOLD: AtomicUsize = AtomicUsize::new(0);
        let open = || opened(&[dir.path()], "veille", || {
            TOLD.fetch_add(1, Ordering::SeqCst);
        })
        .remove(0);
        assert_eq!((open(), open()), (Answer::Silent, Answer::Silent));
        let limit = Instant::now() + Duration::from_secs(20);
        while TOLD.load(Ordering::SeqCst) == 0 && Instant::now() < limit {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(open().is_dir(), "sa réponse tardive sert à l’ouverture suivante");
        assert_eq!(TOLD.load(Ordering::SeqCst), 1);
    }
}
