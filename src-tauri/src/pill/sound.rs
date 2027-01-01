//! Ce qui sonne : un son ou une vidéo de la pastille, et depuis quand elle s’est tue.






use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};


use super::{Pill};

/// Après la vidéo, sa transcription peut encore arriver.
pub(super) const LINGERS: Duration = Duration::from_secs(8);

pub(super) static PLAYING: AtomicBool = AtomicBool::new(false);

pub(super) static STOPPED: Mutex<Option<Instant>> = Mutex::new(None);

/// Une vidéo ou un son passe en ce moment.
pub fn playing() -> bool {
    PLAYING.load(Ordering::Relaxed)
}

/// Il passe, ou vient de passer : ce que le micro rend peut venir de lui.
pub(super) fn sounding() -> bool {
    playing() || STOPPED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).is_some_and(|at| at.elapsed() < LINGERS)
}

/// Dit à la voix et au micro ce que la vue lit. `true` : la lecture vient de commencer, la voix se tait.
pub(super) fn mirror(pill: &Pill) -> bool {
    let now = pill.media_playing();
    let before = PLAYING.swap(now, Ordering::Relaxed);
    if before && !now {
        *STOPPED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Instant::now());
    }
    now && !before
}
