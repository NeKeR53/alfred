//! Réécrit la base du poste sans ce qu’elle a effacé.
//!
//! SQLite ne rend pas les octets d’une valeur effacée. Quand une table grandit, il déplace des lignes d’une page à
//! l’autre et laisse l’ancienne copie dans la place libre ; `secure_delete` ne voit pas ces copies. Seul un fichier réécrit
//! ne contient que ce qui existe.
//!
//! **Aucune écriture n’attend.** `VACUUM` tient le verrou d’écriture jusqu’au bout : plus de 5 s sur une base de 1 Go. Ici,
//! `VACUUM INTO` écrit une copie propre à côté, et ne fait que lire la base. La copie prend ensuite sa place, le temps de
//! fermer, renommer et rouvrir (quelques millisecondes), et seulement si rien n’a été écrit depuis son début. Sinon elle
//! part, et l’appelant réessaie plus tard.
//!
//! **Une coupure ne perd rien.** La copie est relue et mise sur le disque avant ; le renommage est d’un bloc. La base est
//! l’ancienne, entière, ou la neuve, entière. Le journal est vidé et retiré avant : il n’est jamais relu sur l’autre.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use rusqlite::{params, Connection, OpenFlags};

use crate::error::{AppError, AppResult};

/// Un moment calme : aucune écriture pendant ce temps.
const CALM: Duration = Duration::from_secs(1);
/// Moments observés avant de renoncer pour cette fois.
const LOOKS: usize = 30;
/// Temps laissé pour rouvrir la base, si un antivirus la tient un instant.
const REOPEN: Duration = Duration::from_secs(5);

/// Les bases prises par une copie ou par une réécriture.
static CLAIMED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn claimed() -> MutexGuard<'static, Vec<PathBuf>> {
    CLAIMED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Le fichier de la base, pour qui l’ouvre à côté d’Alfred : la copie du jour (`app_backups`) et la réécriture ne se
/// croisent jamais.
pub struct Claim(PathBuf);

impl Claim {
    fn now(path: &Path) -> Option<Self> {
        let mut claimed = claimed();
        if claimed.iter().any(|known| known == path) {
            return None;
        }
        claimed.push(path.to_path_buf());
        Some(Self(path.to_path_buf()))
    }

    /// Attend son tour. Bloquant.
    pub fn wait(path: &Path) -> Self {
        loop {
            if let Some(claim) = Self::now(path) {
                return claim;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        claimed().retain(|known| *known != self.0);
    }
}

fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Retire une copie et son journal, quoi qu’il arrive.
struct Copy(PathBuf);

impl Copy {
    fn remove(&self) -> AppResult<()> {
        for path in [self.0.clone(), beside(&self.0, "-journal")] {
            crate::best_effort::missing_ok(std::fs::remove_file(path))?;
        }
        Ok(())
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        if let Err(error) = self.remove() {
            log::warn!("copie de travail de la base d’Alfred non retirée : {}", error.message);
        }
    }
}

/// Remplace la base par une copie sans restes. `finish` écrit dans la copie, avant l’échange : ce qu’elle dit fait l’est
/// avec lui. `false` : la base est occupée, rien n’a changé. Une erreur (disque plein) ne change rien non plus.
/// Bloquant : hors des fils d’exécution.
pub fn rewrite(db: &crate::held::Mutex<Connection>, path: &Path, finish: impl FnOnce(&Connection) -> AppResult<()>) -> AppResult<bool> {
    let Some(_claim) = Claim::now(path) else { return Ok(false) };
    let copy = Copy(path.with_file_name("alfred-nettoyage.sqlite"));
    // Celle d’un essai coupé.
    copy.remove()?;
    let reader = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    let Some(before) = calm(&reader)? else { return Ok(false) };
    reader.execute("VACUUM INTO ?1", params![copy.0.to_string_lossy()])?;
    if version(&reader)? != before {
        return Ok(false);
    }
    {
        let clean = Connection::open(&copy.0)?;
        if clean.query_row("PRAGMA quick_check(1)", [], |row| row.get::<_, String>(0))? != "ok" {
            return Err(AppError::new("La copie de la base d’Alfred ne se relit pas."));
        }
        finish(&clean)?;
    }
    // SQLite ne met pas lui-même cette copie sur le disque.
    std::fs::OpenOptions::new().write(true).open(&copy.0)?.sync_all()?;
    // Avance le travail de la fermeture, sans tenir la base d’Alfred. `PASSIVE` seulement : `TRUNCATE` prend le verrou
    // d’écriture, et une transaction qui a déjà lu serait refusée aussitôt (« database is locked »).
    reader.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(()))?;
    swap(db, path, &copy.0, reader, before)
}

fn version(reader: &Connection) -> rusqlite::Result<i64> {
    // Ce numéro change quand une autre connexion a écrit.
    reader.query_row("PRAGMA data_version", [], |row| row.get(0))
}

fn calm(reader: &Connection) -> AppResult<Option<i64>> {
    let mut last = version(reader)?;
    for _ in 0..LOOKS {
        std::thread::sleep(CALM);
        let now = version(reader)?;
        if now == last {
            return Ok(Some(now));
        }
        last = now;
    }
    Ok(None)
}

/// Ferme la base, met la copie à sa place et rouvre. Alfred attend ici : rien de long.
fn swap(db: &crate::held::Mutex<Connection>, path: &Path, copy: &Path, reader: Connection, before: i64) -> AppResult<bool> {
    // Sans table : si la base ne se rouvrait pas, une écriture échouerait au lieu de se perdre.
    let nothing = Connection::open_in_memory()?;
    let mut held = db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
    // Personne n’écrit plus : ce que la copie n’a pas vu se voit ici.
    if version(&reader)? != before {
        return Ok(false);
    }
    drop(reader);
    if let Err((open, error)) = std::mem::replace(&mut *held, nothing).close() {
        *held = open;
        return Err(error.into());
    }
    // La dernière connexion fermée retire le journal. Encore là : un autre programme lit la base.
    let alone = !beside(path, "-wal").exists();
    let swapped = if alone { std::fs::rename(copy, path) } else { Ok(()) };
    *held = reopened(path)?;
    drop(held);
    swapped?;
    #[cfg(unix)]
    if let Some(folder) = path.parent() {
        std::fs::File::open(folder)?.sync_all()?;
    }
    Ok(alone)
}

fn reopened(path: &Path) -> AppResult<Connection> {
    let until = Instant::now() + REOPEN;
    loop {
        match crate::app_db::ready(path) {
            Err(error) if Instant::now() > until => {
                log::error!("la base d’Alfred ne se rouvre pas après son nettoyage : {}", error.message);
                return Err(error);
            }
            Err(_) => {}
            opened => return opened,
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
