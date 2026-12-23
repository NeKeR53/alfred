//! Un `Mutex` qui se défend contre lui-même. En essai et en développement, il échoue tout de suite, avec les deux
//! endroits du code, quand :
//!
//! - un fil reprend un verrou qu’il tient déjà : il s’attendrait pour toujours (l’écoute de réunion a gelé Alfred ainsi,
//!   du 21 au 23 décembre 2026) ;
//! - deux verrous se prennent dans un ordre ici, dans l’autre là : deux fils peuvent s’attendre l’un l’autre.
//!
//! Dans la version livrée, c’est le `Mutex` de la bibliothèque standard : ni contrôle, ni coût.

use std::ops::{Deref, DerefMut};
use std::sync::{LockResult, MutexGuard, PoisonError};

pub struct Mutex<T> {
    #[cfg(debug_assertions)]
    name: &'static str,
    inner: std::sync::Mutex<T>,
}

pub struct Guard<'a, T> {
    // Avant `_held` : le verrou se rend, puis s’oublie.
    inner: MutexGuard<'a, T>,
    #[cfg(debug_assertions)]
    _held: watch::Held,
}

impl<T> Mutex<T> {
    /// `name` le désigne dans l’erreur, et dans l’ordre des verrous.
    pub const fn new(name: &'static str, value: T) -> Self {
        #[cfg(not(debug_assertions))]
        let _ = name;
        Self {
            #[cfg(debug_assertions)]
            name,
            inner: std::sync::Mutex::new(value),
        }
    }

    #[track_caller]
    pub fn lock(&self) -> LockResult<Guard<'_, T>> {
        #[cfg(debug_assertions)]
        let held = watch::Held::new(std::ptr::from_ref(&self.inner).cast::<()>() as usize, self.name);
        let guard = |inner| Guard {
            inner,
            #[cfg(debug_assertions)]
            _held: held,
        };
        match self.inner.lock() {
            Ok(inner) => Ok(guard(inner)),
            Err(poisoned) => Err(PoisonError::new(guard(poisoned.into_inner()))),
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
