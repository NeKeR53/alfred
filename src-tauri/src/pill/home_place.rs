//! La place d’Alfred dans la barre des tâches, quand il y vit.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;



use super::home::{Follower, Spot};


pub(super) static WANTED: AtomicBool = AtomicBool::new(false);

pub(super) static FOLLOWER: Mutex<Follower> = Mutex::new(Follower::new());

pub(super) fn follower() -> std::sync::MutexGuard<'static, Follower> {
    FOLLOWER.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Sa place dans la barre, s’il y vit en ce moment.
pub fn spot() -> Option<Spot> {
    WANTED.load(Ordering::Relaxed).then(|| follower().spot()).flatten()
}
