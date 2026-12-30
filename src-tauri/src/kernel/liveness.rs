//! Ce que le gardien des verrous (`watchman.rs`) échange avec le reste d’Alfred, sans métier : le son reçu d’un
//! enregistrement, le micro inventé des copies d’essai, le gel d’essai.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

/// Un enregistrement qui n’a rien reçu depuis ce temps n’avance plus.
pub(crate) const RECORDING_ALIVE: Duration = Duration::from_secs(10);
/// Dernier son reçu d’une réunion ou d’une dictée, en millisecondes d’éveil. Sans verrou.
static HEARD: AtomicU64 = AtomicU64::new(0);

/// Copie d’essai au son inventé (`ALFRED_TEST_SOUND`).
static TRIAL_SOUND: AtomicBool = AtomicBool::new(false);

/// Une réunion ou une dictée vient de recevoir du son.
pub fn recording_beat() {
    HEARD.store(crate::kernel::awake::now().as_millis() as u64, Ordering::Relaxed);
}

pub fn recording(now: Duration) -> bool {
    let heard = HEARD.load(Ordering::Relaxed);
    heard != 0 && now.checked_sub(Duration::from_millis(heard)).is_some_and(|silent| silent < RECORDING_ALIVE)
}

/// Le micro se remplace-t-il par un son inventé ? Jamais dans l’Alfred de l’utilisateur.
pub fn trial_sound() -> bool {
    TRIAL_SOUND.load(Ordering::Relaxed)
}

/// Ce son inventé : un souffle, dix fois par seconde, jusqu’à l’arrêt.
pub fn invented_sound(rate: u32, mut push: impl FnMut(&[f32]) + Send + 'static) -> (std::sync::mpsc::Sender<()>, std::thread::JoinHandle<()>) {
    let (stop, stopped) = std::sync::mpsc::channel::<()>();
    let chunk: Vec<f32> = (0..rate / 10).map(|at| if at % 80 < 40 { 0.01 } else { -0.01 }).collect();
    let thread = std::thread::spawn(move || {
        while stopped.recv_timeout(Duration::from_millis(100)) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            push(&chunk);
        }
    });
    (stop, thread)
}

/// Endort le fil pour toujours : ce qu’il tient ne sera pas rendu.
pub fn forever() -> ! {
    loop {
        std::thread::park();
    }
}


/// Dit par le gardien au démarrage, pour une copie d’essai seulement.
pub fn set_trial_sound(on: bool) {
    TRIAL_SOUND.store(on, Ordering::Relaxed);
}
