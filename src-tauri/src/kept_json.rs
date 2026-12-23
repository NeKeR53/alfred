//! Fichiers JSON gardés après lecture (`module.json`, `alfred.lock.json`). Les boucles de fond relisent tous les modules
//! chaque seconde : un fichier inchangé n’est ni rouvert ni analysé de nouveau.
//!
//! Le disque reste la seule vérité : chaque lecture compare la signature du fichier (dates, taille, et numéro sous Unix).
//! Un fichier changé à la main, par git ou par un agent est donc vu à la lecture suivante, comme avant. Trois gardes pour
//! ce que la signature ne dit pas :
//!
//! - un fichier modifié à l’instant ne se garde pas : une seconde écriture, de même taille, pourrait porter la même date
//!   (deux secondes de précision sur certains disques, une horloge décalée sur un partage) ;
//! - la surveillance de l’espace oublie tout à chaque changement ([`Kept::forget`]) ;
//! - rien ne sert plus de [`MAX_AGE`] sans relecture entière, pour un outil qui remettrait la date d’origine.

use std::collections::HashMap;
use std::fs::Metadata;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

/// Un fichier modifié depuis moins longtemps se relit à chaque fois.
const SETTLED: Duration = Duration::from_secs(3);
const MAX_AGE: Duration = Duration::from_secs(60);

#[derive(Clone, PartialEq)]
pub(crate) struct Signature {
    modified: SystemTime,
    size: u64,
    /// Unix : numéro du fichier et date de son dernier changement, que rien ne permet de remettre en arrière. Windows :
    /// date de création, qui change quand un autre fichier prend la place.
    identity: (u64, i64, i64),
}

impl Signature {
    /// `None` : date illisible, ce fichier ne se garde pas.
    pub(crate) fn of(known: &Metadata) -> Option<Self> {
        #[cfg(unix)]
        let identity = {
            use std::os::unix::fs::MetadataExt;
            (known.ino(), known.ctime(), known.ctime_nsec())
        };
        #[cfg(windows)]
        let identity = (std::os::windows::fs::MetadataExt::creation_time(known), 0, 0);
        Some(Self { modified: known.modified().ok()?, size: known.len(), identity })
    }

    /// Assez ancien pour qu’une écriture suivante porte une autre date. Une date à venir ne l’est jamais.
    pub(crate) fn settled(&self) -> bool {
        self.modified.elapsed().is_ok_and(|age| age >= SETTLED)
    }
}

struct Entry<T> {
    signature: Signature,
    read_at: Instant,
    value: Arc<T>,
}

pub struct Kept<T>(Mutex<Option<HashMap<PathBuf, Entry<T>>>>);

impl<T> Kept<T> {
    pub const fn new() -> Self {
        Self(Mutex::new(None))
    }

    fn entries(&self) -> MutexGuard<'_, Option<HashMap<PathBuf, Entry<T>>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Le contenu analysé de `path`. Une erreur (fichier absent, JSON illisible) ne se garde jamais.
    pub fn read<E: From<io::Error>>(&self, path: &Path, parse: impl FnOnce(&str) -> Result<T, E>) -> Result<Arc<T>, E> {
        // Avant la lecture : un changement survenu entre les deux laisse une signature périmée, donc une relecture.
        let signature = match std::fs::metadata(path) {
            Ok(known) => Signature::of(&known),
            Err(error) => {
                self.drop_entry(path);
                return Err(error.into());
            }
        };
        if let Some(signature) = &signature {
            let entries = self.entries();
            let known = entries.as_ref().and_then(|entries| entries.get(path));
            if let Some(entry) = known.filter(|entry| entry.signature == *signature && entry.read_at.elapsed() < MAX_AGE) {
                return Ok(entry.value.clone());
            }
        }
        self.drop_entry(path);
        let value = Arc::new(parse(&std::fs::read_to_string(path)?)?);
        if let Some(signature) = signature.filter(Signature::settled) {
            let entry = Entry { signature, read_at: Instant::now(), value: value.clone() };
            self.entries().get_or_insert_default().insert(path.to_path_buf(), entry);
        }
        Ok(value)
    }

    fn drop_entry(&self, path: &Path) {
        if let Some(entries) = self.entries().as_mut() {
            entries.remove(path);
        }
    }

    pub fn forget(&self) {
        *self.entries() = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<serde_json::Value, io::Error> {
        serde_json::from_str(text).map_err(io::Error::other)
    }

    fn date(path: &Path, back: Duration) {
        std::fs::File::options().write(true).open(path).unwrap().set_modified(SystemTime::now() - back).unwrap();
    }

    const OLD: Duration = Duration::from_secs(3_600);

    #[test]
    fn an_unchanged_file_is_read_once_and_any_change_is_seen_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("module.json");
        let kept = Kept::new();
        std::fs::write(&path, r#"{"n":1}"#).unwrap();
        date(&path, OLD);
        let first = kept.read(&path, parse).unwrap();
        assert!(Arc::ptr_eq(&first, &kept.read(&path, parse).unwrap()), "inchangé : ni rouvert, ni analysé");

        // À la main : même taille, tout de suite.
        std::fs::write(&path, r#"{"n":2}"#).unwrap();
        assert_eq!(kept.read(&path, parse).unwrap()["n"], 2);
        // Deux écritures de suite, de même taille, à la même date : la seconde se voit aussi.
        let same = SystemTime::now();
        for n in 3..6 {
            std::fs::write(&path, format!(r#"{{"n":{n}}}"#)).unwrap();
            std::fs::File::options().write(true).open(&path).unwrap().set_modified(same).unwrap();
            assert_eq!(kept.read(&path, parse).unwrap()["n"], n);
        }

        // Comme git : un autre fichier prend la place, plus ancien que celui d’avant.
        date(&path, OLD);
        kept.read(&path, parse).unwrap();
        let other = dir.path().join("autre");
        std::fs::write(&other, r#"{"n":7}"#).unwrap();
        date(&other, OLD * 2);
        std::fs::rename(&other, &path).unwrap();
        assert_eq!(kept.read(&path, parse).unwrap()["n"], 7);
    }

    #[test]
    fn a_missing_or_broken_file_is_an_error_and_never_the_last_value() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("module.json");
        let kept = Kept::new();
        std::fs::write(&path, r#"{"n":1}"#).unwrap();
        date(&path, OLD);
        kept.read(&path, parse).unwrap();
        std::fs::write(&path, r#"{"n":"#).unwrap();
        date(&path, OLD);
        assert!(kept.read(&path, parse).is_err());
        std::fs::remove_file(&path).unwrap();
        assert_eq!(kept.read(&path, parse).unwrap_err().kind(), io::ErrorKind::NotFound);
        std::fs::write(&path, r#"{"n":2}"#).unwrap();
        assert_eq!(kept.read(&path, parse).unwrap()["n"], 2);
    }

    #[test]
    fn a_file_from_the_future_is_never_kept_and_forgetting_reads_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("module.json");
        let kept = Kept::new();
        std::fs::write(&path, r#"{"n":1}"#).unwrap();
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(SystemTime::now() + OLD).unwrap();
        let first = kept.read(&path, parse).unwrap();
        assert!(!Arc::ptr_eq(&first, &kept.read(&path, parse).unwrap()));
        date(&path, OLD);
        let first = kept.read(&path, parse).unwrap();
        kept.forget();
        assert!(!Arc::ptr_eq(&first, &kept.read(&path, parse).unwrap()));
    }
}
