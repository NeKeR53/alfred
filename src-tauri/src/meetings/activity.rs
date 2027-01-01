//! L’activité : l’enregistrement et les traitements en cours.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, OnceLock};

#[derive(Default)]
pub(super) struct Activity {
    /// La réunion en cours d’enregistrement, et de quoi l’arrêter.
    pub(super) recording: Option<(String, Arc<AtomicBool>)>,
    /// Réunions en cours de traitement (transcription, import, séparation des voix), et leur avancement.
    pub(super) busy: std::collections::HashMap<String, f32>,
    /// Imports à annuler.
    pub(super) cancelled: std::collections::HashSet<String>,
}

#[track_caller]
pub(super) fn activity() -> crate::kernel::held::Guard<'static, Activity> {
    activity_lock().lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn activity_lock() -> &'static crate::kernel::held::Mutex<Activity> {
    static ACTIVITY: OnceLock<crate::kernel::held::Mutex<Activity>> = OnceLock::new();
    ACTIVITY.get_or_init(|| crate::kernel::held::Mutex::new("réunions", Activity::default()))
}

/// Gel d’essai (copie isolée, AP-185) : le tenir sans le rendre.
pub(crate) fn freeze() -> ! {
    let _activity = activity_lock().lock();
    crate::kernel::liveness::forever()
}

/// Pris, et d’où (gardien des verrous, AP-185) ? Sans l’attendre.
pub(crate) fn taken() -> Option<crate::kernel::held::Taken> {
    activity_lock().taken()
}
