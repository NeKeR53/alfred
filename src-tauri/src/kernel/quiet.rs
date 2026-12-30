//! Boucles de fond qui lisent la base de l’espace (tâches, événements, texte des fichiers, vecteurs). Elles ouvraient la
//! base toutes les 5 ou 10 secondes, même sans rien à faire. Une base inchangée depuis un passage qui n’a rien trouvé ne
//! se rouvre plus : seules les dates et tailles de ses fichiers se lisent.
//!
//! Dans le doute, le passage a lieu : réveil demandé, écriture récente, fichier illisible, autre espace, autre contexte.
//! Rien ne reste plus de [`FULL_EVERY`] sans passage entier.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::kernel::kept_json::Signature;
use crate::kernel::space::Space;

const FULL_EVERY: Duration = Duration::from_secs(60);

/// La base et son journal WAL : une écriture change l’un ou l’autre.
#[derive(Clone, PartialEq)]
struct Stamp {
    base: Signature,
    journal: Option<Signature>,
}

impl Stamp {
    /// `None` : un fichier illisible, ou écrit à l’instant (l’écriture suivante pourrait porter la même date).
    fn of(space: &Space) -> Option<Self> {
        let known = |path: &Path| match std::fs::metadata(path) {
            Ok(known) => Signature::of(&known).filter(Signature::settled).map(Some),
            Err(error) if error.kind() == ErrorKind::NotFound => Some(None),
            Err(_) => None,
        };
        let base = space.local_dir().join("data.sqlite");
        Some(Self { base: known(&base)??, journal: known(&base.with_extension("sqlite-wal"))? })
    }
}

struct Idle {
    space: PathBuf,
    context: String,
    stamp: Stamp,
    at: Instant,
}

/// Le dernier passage d’une boucle qui n’a rien trouvé à faire.
pub struct Quiet(Mutex<Option<Idle>>);

impl Quiet {
    pub const fn new() -> Self {
        Self(Mutex::new(None))
    }

    /// Fait le passage, sauf s’il ne peut rien trouver de neuf. `look` rend `true` quand il n’y avait rien à faire.
    /// `context` : ce dont le passage dépend hors de la base (modèle installé, modules exclus).
    pub fn look<E>(&self, space: &Space, context: &str, woken: bool, look: impl FnOnce() -> Result<bool, E>) -> Result<(), E> {
        // Avant le passage : une écriture survenue pendant laisse une marque périmée, donc un autre passage.
        let stamp = Stamp::of(space);
        {
            let mut last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let same = last.as_ref().is_some_and(|idle| {
                idle.space == space.root && idle.context == context && Some(&idle.stamp) == stamp.as_ref() && idle.at.elapsed() < FULL_EVERY
            });
            if same && !woken {
                return Ok(());
            }
            *last = None;
        }
        if look()? {
            if let Some(stamp) = stamp {
                let idle = Idle { space: space.root.clone(), context: context.to_string(), stamp, at: Instant::now() };
                *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(idle);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::error::{AppError, AppResult};
    use std::time::SystemTime;

    /// La base n’a pas bougé depuis une heure.
    fn settle(space: &Space) {
        for name in ["data.sqlite", "data.sqlite-wal"] {
            if let Ok(file) = std::fs::File::options().write(true).open(space.local_dir().join(name)) {
                file.set_modified(SystemTime::now() - Duration::from_secs(3_600)).unwrap();
            }
        }
    }

    fn looked(quiet: &Quiet, space: &Space, context: &str, woken: bool, idle: bool) -> bool {
        let mut looked = false;
        quiet
            .look(space, context, woken, || -> AppResult<bool> {
                looked = true;
                // Un vrai passage ouvre et ferme la base : cela seul ne compte pas pour un changement.
                crate::space::space_db::open(space)?.query_row("SELECT count(*) FROM _alfred_migrations", [], |row| row.get::<_, i64>(0))?;
                Ok(idle)
            })
            .unwrap();
        looked
    }

    #[test]
    fn an_unchanged_base_is_not_opened_again_and_any_doubt_opens_it() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(&dir.path().join("un"), Some("Un")).unwrap();
        let quiet = Quiet::new();
        assert!(looked(&quiet, &space, "", false, true), "pas encore de base");
        assert!(looked(&quiet, &space, "", false, true), "base écrite à l’instant");
        settle(&space);
        assert!(looked(&quiet, &space, "", false, true));
        assert!(!looked(&quiet, &space, "", false, true), "rien n’a changé");
        assert!(looked(&quiet, &space, "", true, true), "réveil demandé");
        assert!(looked(&quiet, &space, "modèle installé", false, true), "autre contexte");
        assert!(!looked(&quiet, &space, "modèle installé", false, true));

        // Une écriture d’ailleurs, connexion encore ouverte (journal) puis fermée (base).
        let other = crate::space::space_db::open(&space).unwrap();
        other.execute("INSERT INTO _alfred_migrations (module, name, applied_at) VALUES ('a', 'b', 'c')", []).unwrap();
        assert!(looked(&quiet, &space, "modèle installé", false, true), "journal écrit");
        drop(other);
        assert!(looked(&quiet, &space, "modèle installé", false, true), "base écrite");

        let second = Space::open_or_create(&dir.path().join("deux"), Some("Deux")).unwrap();
        settle(&space);
        assert!(looked(&quiet, &space, "", false, true));
        assert!(looked(&quiet, &second, "", false, true), "autre espace");
    }

    #[test]
    fn a_look_that_found_work_or_failed_is_done_again() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(dir.path(), Some("Test")).unwrap();
        drop(crate::space::space_db::open(&space).unwrap());
        settle(&space);
        let quiet = Quiet::new();
        assert!(looked(&quiet, &space, "", false, false));
        assert!(looked(&quiet, &space, "", false, true));
        assert!(!looked(&quiet, &space, "", false, true));
        assert!(quiet.look(&space, "", true, || Err::<bool, _>(AppError::new("base occupée"))).is_err());
        assert!(looked(&quiet, &space, "", false, true), "un échec n’est pas « rien à faire »");
    }
}
