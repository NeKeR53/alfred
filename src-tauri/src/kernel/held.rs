//! Un `Mutex` qui se défend contre lui-même. En essai et en développement, il échoue tout de suite, avec les deux
//! endroits du code, quand :
//!
//! - un fil reprend un verrou qu’il tient déjà : il s’attendrait pour toujours (l’écoute de réunion a gelé Alfred ainsi,
//!   du 21 au 23 décembre 2026) ;
//! - deux verrous se prennent dans un ordre ici, dans l’autre là : deux fils peuvent s’attendre l’un l’autre.
//!
//! Dans la version livrée, c’est le `Mutex` de la bibliothèque standard, sans contrôle. Il retient seulement l’endroit
//! qui le tient, pour le gardien des verrous (AP-185, `watchman.rs`) : deux écritures en mémoire par prise.

use std::ops::{Deref, DerefMut};
use std::panic::Location;
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering};
use std::sync::{LockResult, MutexGuard, PoisonError, TryLockError};

/// Un verrou pris : son nom, le numéro de sa prise (il change à chaque nouvelle) et l’endroit qui l’a prise.
#[derive(Debug, Clone, Copy)]
pub struct Taken {
    pub name: &'static str,
    pub turn: u64,
    pub place: Option<&'static Location<'static>>,
}

pub struct Mutex<T> {
    name: &'static str,
    turn: AtomicU64,
    holder: AtomicPtr<Location<'static>>,
    inner: std::sync::Mutex<T>,
}

/// Oublie l’endroit avant que le verrou ne soit rendu.
struct Release<'a>(&'a AtomicPtr<Location<'static>>);

impl Drop for Release<'_> {
    fn drop(&mut self) {
        self.0.store(std::ptr::null_mut(), Ordering::Release);
    }
}

pub struct Guard<'a, T> {
    // Avant `inner` : l’endroit s’oublie tant que le verrou est à nous.
    _holder: Release<'a>,
    // Avant `_held` : le verrou se rend, puis s’oublie.
    inner: MutexGuard<'a, T>,
    #[cfg(debug_assertions)]
    _held: watch::Held,
}

impl<T> Mutex<T> {
    /// `name` le désigne dans l’erreur, et dans l’ordre des verrous.
    pub const fn new(name: &'static str, value: T) -> Self {
        Self {
            name,
            turn: AtomicU64::new(0),
            holder: AtomicPtr::new(std::ptr::null_mut()),
            inner: std::sync::Mutex::new(value),
        }
    }

    #[track_caller]
    pub fn lock(&self) -> LockResult<Guard<'_, T>> {
        let here = Location::caller();
        #[cfg(debug_assertions)]
        let held = watch::Held::new(std::ptr::from_ref(&self.inner).cast::<()>() as usize, self.name);
        let guard = |inner| {
            self.turn.fetch_add(1, Ordering::Relaxed);
            self.holder.store(std::ptr::from_ref(here).cast_mut(), Ordering::Release);
            Guard {
                _holder: Release(&self.holder),
                inner,
                #[cfg(debug_assertions)]
                _held: held,
            }
        };
        match self.inner.lock() {
            Ok(inner) => Ok(guard(inner)),
            Err(poisoned) => Err(PoisonError::new(guard(poisoned.into_inner()))),
        }
    }

    /// Le verrou est-il pris ? Sans jamais l’attendre.
    pub fn taken(&self) -> Option<Taken> {
        let turn = self.turn.load(Ordering::Relaxed);
        match self.inner.try_lock() {
            Err(TryLockError::WouldBlock) => {
                let place = self.holder.load(Ordering::Acquire);
                // SAFETY : seuls des `&'static Location` y sont rangés.
                Some(Taken { name: self.name, turn, place: unsafe { place.cast_const().as_ref() } })
            }
            _ => None,
        }
    }
}

impl<T> Deref for Guard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.inner
    }
}

impl<T> DerefMut for Guard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.inner
    }
}

/// Essais qui gardent un verrou commun à tout le processus : chacun rejoue `test` (chemin complet) dans un processus à
/// lui, pour ne pas retenir les autres. Vrai : c’est fait, l’appelant n’a plus qu’à rendre la main.
#[cfg(all(test, unix))]
pub fn ran_alone(test: &str) -> bool {
    const ALONE: &str = "ALFRED_TEST_ALONE";
    if std::env::var_os(ALONE).is_some() {
        return false;
    }
    let out = std::process::Command::new(std::env::current_exe().expect("l’essai"))
        .args(["--exact", test, "--nocapture"])
        .env(ALONE, "1")
        .output()
        .expect("l’essai relancé");
    let told = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && told.contains("1 passed"), "{told}");
    true
}

#[cfg(debug_assertions)]
mod watch {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::panic::Location;
    use std::sync::{Mutex, PoisonError};

    type Place = &'static Location<'static>;

    thread_local! {
        /// Verrous tenus par ce fil : adresse, nom, endroit.
        static HELD: RefCell<Vec<(usize, &'static str, Place)>> = const { RefCell::new(Vec::new()) };
    }

    /// Ordres déjà vus : « le premier tenu, le second pris », et où.
    static ORDERS: Mutex<Option<HashMap<(&'static str, &'static str), (Place, Place)>>> = Mutex::new(None);

    pub struct Held(usize);

    impl Held {
        #[track_caller]
        pub fn new(address: usize, name: &'static str) -> Self {
            let here = Location::caller();
            let held = HELD.with_borrow(Clone::clone);
            if let Some((_, _, place)) = held.iter().find(|(known, ..)| *known == address) {
                panic!("Interblocage : ce fil reprend le verrou « {name} » en {here}, il le tient depuis {place}.");
            }
            for (_, other, place) in held.iter().filter(|(_, other, _)| *other != name) {
                let reversed = {
                    let mut orders = ORDERS.lock().unwrap_or_else(PoisonError::into_inner);
                    let orders = orders.get_or_insert_default();
                    orders.entry((other, name)).or_insert((place, here));
                    orders.get(&(name, *other)).copied()
                };
                if let Some((first, second)) = reversed {
                    panic!("Interblocage possible : « {other} » (en {place}) puis « {name} » (en {here}), mais l’ordre inverse en {first} puis {second}.");
                }
            }
            HELD.with_borrow_mut(|held| held.push((address, name, here)));
            Self(address)
        }
    }

    impl Drop for Held {
        fn drop(&mut self) {
            let _ = HELD.try_with(|held| held.borrow_mut().retain(|(address, ..)| *address != self.0));
        }
    }
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;

    fn message(work: impl FnOnce() + std::panic::UnwindSafe) -> String {
        let panic = std::panic::catch_unwind(work).expect_err("le verrou proteste");
        panic.downcast_ref::<String>().cloned().unwrap_or_default()
    }

    /// Le défaut de l’écoute de réunion : pris deux fois dans une même expression. Il se dit au lieu d’attendre.
    #[test]
    fn a_thread_that_takes_its_own_lock_again_fails_at_once_with_both_places() {
        static BASE: Mutex<i32> = Mutex::new("essai-repris", 1);
        fn read() -> i32 {
            *BASE.lock().unwrap_or_else(PoisonError::into_inner)
        }
        let told = message(|| {
            let _ = (*BASE.lock().unwrap(), read());
        });
        assert!(told.contains("essai-repris") && told.matches("held.rs:").count() == 2, "{told}");
        assert_eq!(read(), 1, "relâché, il se reprend");
    }

    /// Une garde sans nom vit jusqu’à la fin de l’instruction : `pill().a().or_else(|| pill().b())` s’attend lui-même,
    /// pour toujours (AP-184 : quatre heures sans agent ni automatisation). Un essai ne passe pas partout ; le code, si.
    #[test]
    fn no_statement_takes_the_same_lock_twice() {
        const TAKERS: [&str; 8] = ["pill()", "registry()", "activity()", "openings()", "lock_db(state)", "lock_db(&state)", "db(state)", "app_db.lock()"];
        fn sources(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    sources(&path, found);
                } else if path.extension().is_some_and(|extension| extension == "rs") && !path.ends_with("kernel/held.rs") {
                    found.push(path);
                }
            }
        }
        /// Ce qui suit l’appel dans son instruction, ou avant le bloc d’un `if`.
        fn rest(code: &str) -> &str {
            let mut depth = 0;
            for (at, c) in code.char_indices() {
                match c {
                    '{' | ';' | ',' if depth == 0 => return &code[..at],
                    '(' | '[' | '{' => depth += 1,
                    ')' | ']' | '}' if depth == 0 => return &code[..at],
                    ')' | ']' | '}' => depth -= 1,
                    // Chaque côté d’un « ou », d’un « et » rend ses gardes.
                    '|' | '&' if depth == 0 && code[at + 1..].starts_with(c) => return &code[..at],
                    _ => {}
                }
            }
            code
        }
        /// `taker` en mot entier : `pill()` n’est pas `the_pill()`, et `fn pill()` le définit.
        fn places<'a>(code: &'a str, taker: &'a str) -> impl Iterator<Item = usize> + 'a {
            code.match_indices(taker).map(|(at, _)| at).filter(|at| {
                let before = &code[..*at];
                !before.ends_with(|c: char| c.is_alphanumeric() || c == '_') && !before.ends_with("fn ")
            })
        }
        fn twice(code: &str) -> Option<(usize, &'static str)> {
            TAKERS.into_iter().find_map(|taker| {
                let found = places(code, taker).find(|at| places(rest(&code[at + taker.len()..]), taker).next().is_some())?;
                Some((code[..found].lines().count(), taker))
            })
        }
        assert!(twice("let a = pill().news(id).or_else(|| asks.then(|| pill().asked(id)).flatten());").is_some(), "le défaut d’AP-184");
        assert!(twice("let a = { let pill = pill(); pill.news(id) }; if pill().open() { pill().close(); }").is_none());
        let mut files = Vec::new();
        sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        let wrong: Vec<String> = files
            .iter()
            .filter_map(|file| {
                let code: Vec<String> = std::fs::read_to_string(file).unwrap().lines().map(|line| line.split("//").next().unwrap_or_default().to_string()).collect();
                twice(&code.join("\n")).map(|(line, taker)| format!("{}:{line} : {taker}", file.display()))
            })
            .collect();
        assert!(files.len() > 100 && wrong.is_empty(), "Le même verrou, pris deux fois dans une instruction : {wrong:#?}");
    }

    /// Deux verrous pris dans les deux ordres : dit dès la seconde fois, même sans course.
    #[test]
    fn two_locks_taken_in_both_orders_are_told() {
        static ONE: Mutex<()> = Mutex::new("essai-un", ());
        static TWO: Mutex<()> = Mutex::new("essai-deux", ());
        {
            let _one = ONE.lock().unwrap();
            let _two = TWO.lock().unwrap();
        }
        let told = message(|| {
            let _two = TWO.lock().unwrap();
            let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        });
        assert!(told.contains("essai-un") && told.contains("ordre inverse"), "{told}");
    }
}
