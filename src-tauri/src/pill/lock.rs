//! Le verrou de la pastille : la prendre, la geler pour un essai, lire ce qu’il regarde.


use super::ended_runs;
use std::sync::OnceLock;
use super::adapters::window;
use super::{Pill};
use super::{APP};

#[track_caller]
pub(super) fn pill() -> crate::kernel::held::Guard<'static, Pill> {
    let mut pill = pill_lock().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    ended_runs::note_ended(&mut pill);
    pill
}

pub(super) fn pill_lock() -> &'static crate::kernel::held::Mutex<Pill> {
    static PILL: OnceLock<crate::kernel::held::Mutex<Pill>> = OnceLock::new();
    PILL.get_or_init(|| crate::kernel::held::Mutex::new("pastille", Pill::default()))
}

/// La pastille est-elle prise, et d’où (gardien des verrous, AP-185) ? Sans l’attendre.
pub(crate) fn taken() -> Option<crate::kernel::held::Taken> {
    pill_lock().taken()
}

/// Gel d’essai (copie isolée, AP-185) : la tenir sans la rendre.
pub(crate) fn freeze() -> ! {
    let _pill = pill();
    crate::kernel::liveness::forever()
}

/// Essais : la prendre sans la rendre, comme le défaut d’AP-184.
#[cfg(all(test, unix))]
pub(crate) fn hold_for_test() -> crate::kernel::held::Guard<'static, Pill> {
    pill()
}

/// L’utilisateur a ce fil sous les yeux : ce qui y arrive ne passe pas en plus par la pastille.
pub(super) fn is_viewed(conversation: &str) -> bool {
    pill().viewed.as_deref() == Some(conversation) && APP.get().is_none_or(window::alfred_focused)
}
