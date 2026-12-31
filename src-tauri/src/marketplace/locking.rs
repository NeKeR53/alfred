//! Qui peut lire ou changer les clones et les modules en même temps.

use std::cell::RefCell;
use std::sync::RwLock;
use std::sync::RwLockWriteGuard;

/// Une seule opération à la fois : deux commandes ne doivent pas déplacer le même clone, ni remplacer les mêmes
/// modules (vérification périodique pendant une publication, par exemple).
pub(super) static OPERATIONS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// Contenu des clones et des modules installés : une lecture locale le partage ; une opération qui les change le tient
/// seule. L’attente du réseau ne le tient jamais ([`network`]) : avec un dépôt qui ne répond pas, le catalogue et les
/// mises à jour connues s’affichent quand même.
pub(super) static CLONES: RwLock<()> = RwLock::new(());

thread_local! {
    /// Tenu par ce fil pour toute une opération.
    pub(super) static HELD: RefCell<Option<RwLockWriteGuard<'static, ()>>> = const { RefCell::new(None) };
}

pub(super) fn hold() -> RwLockWriteGuard<'static, ()> {
    CLONES.write().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Attend le réseau sans retenir les lectures : rien n’est encore changé, l’opération reprend les clones ensuite.
pub(super) fn network<T>(work: impl FnOnce() -> T) -> T {
    let held = HELD.with(|held| held.borrow_mut().take()).is_some();
    let result = work();
    if held {
        let guard = hold();
        HELD.with(|held| *held.borrow_mut() = Some(guard));
    }
    result
}

/// Change un clone, seul.
pub(super) fn exclusive<T>(work: impl FnOnce() -> T) -> T {
    let _guard = if HELD.with(|held| held.borrow().is_some()) { None } else { Some(hold()) };
    work()
}

/// Rend les clones à la fin d’une opération, même interrompue par une panique.
pub(super) struct FreeClones;

impl Drop for FreeClones {
    fn drop(&mut self) {
        HELD.with(|held| held.borrow_mut().take());
    }
}
