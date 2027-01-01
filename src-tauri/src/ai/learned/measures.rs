//! Les mesures d’une décision : ce que la pastille en a tiré.

use std::sync::Mutex;

use super::decided::Outcome;
use super::memory::store;
use super::store::Measures;
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

/// Compte l’issue d’une lecture demandée par la pastille.
pub fn count(state: &AppState, id: &str, outcome: Outcome) {
    let _ = measure(state, id, |measures| {
        *match outcome {
            Outcome::Sure => &mut measures.sure,
            Outcome::Unsure => &mut measures.unsure,
            Outcome::Slow => &mut measures.slow,
            Outcome::Cold => &mut measures.cold,
            Outcome::Failed => &mut measures.failed,
        } += 1;
    });
}

/// Change les mesures d’une décision ; une à la fois : une lecture en retard n’efface pas le compte d’une autre.
pub(super) fn measure(state: &AppState, id: &str, change: impl FnOnce(&mut Measures)) -> AppResult<Measures> {
    static CHANGING: Mutex<()> = Mutex::new(());
    let _changing = CHANGING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let store = store(state, id)?;
    let mut measures = store.measures();
    change(&mut measures);
    store.save_measures(&measures)?;
    Ok(measures)
}
