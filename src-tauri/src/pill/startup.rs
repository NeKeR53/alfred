//! Brancher la pastille au démarrage.

use super::slot;
use crate::kernel::state::AppState;
use std::sync::Arc;
#[cfg(windows)]
use super::{adapters, PROMOTED_SETTING};
#[cfg(windows)]
use serde_json::json;
use super::{APP, KEEP_SETTING, QUESTIONS_SETTING, Question, Report, Screen, WINDOW_SHORTCUTS, activities, background, home_life, kept, launch, panels, pill, shortcut, tell, publish};

/// Branche la pastille au démarrage : questions gardées, raccourci, événement « Parler à Alfred ».
pub fn install(app: &Screen, state: &Arc<AppState>) {
    let _ = APP.set(app.clone());
    state.runs();
    // Avant que la fenêtre ne relance un tour : ce qui est « en cours » vient de l’arrêt.
    let running = kept::running(state);
    let mut cut = Vec::new();
    let stored_questions = match state.app_db.lock() {
        Ok(db) => {
            let read = |key: &str| crate::kernel::app_db::get_setting(&db, key).ok().flatten();
            let wanted = shortcut::resolve(|slot| read(slot.setting()), read(WINDOW_SHORTCUTS).as_ref());
            for slot in slot::Slot::ALL {
                shortcut::remember(slot, &wanted[slot as usize]);
            }
            kept::set_keep(read(KEEP_SETTING).as_ref());
            if let Err(error) = kept::restore(&db, &mut pill()) {
                log::warn!("Cartes de la pile non reprises : {}", error.message);
            }
            match running.and_then(|running| kept::cut_turns(&db, running)) {
                Ok(found) => cut = found,
                Err(error) => log::warn!("Tours coupés par l’arrêt non relus : {}", error.message),
            }
            crate::kernel::app_db::get_setting(&db, QUESTIONS_SETTING).ok().flatten()
        }
        Err(_) => None,
    };
    if let Some(kept) = stored_questions.and_then(|value| serde_json::from_value::<Vec<Question>>(value).ok()) {
        pill().restore_questions(kept);
    }
    // L’agent se lit hors du verrou de la base.
    for report in cut {
        let agent = tell::worker(state, &state.port::<dyn crate::agents::api::Roster>().agent_of(state, &report.conversation));
        pill().file(Report { agent, ..report });
    }
    shortcut::apply(app);
    activities::install(state);
    publish(state, false);
    state.port::<dyn crate::desk::api::Silence>().restore(state);
    // Programmé avant l’arrêt : à l’heure, ou en retard, il part ou le dit.
    launch::watch(state);
    // La page se charge cachée : le premier mot d’Alfred n’attendra pas.
    let prepared = app.clone();
    background(async move { panels::prepare(&prepared) });
    home_life::start(app);
    #[cfg(windows)]
    keep_icon_visible(state);
    // L’aiguilleur télécharge son modèle s’il manque (AP-91).
    state.port::<dyn crate::ai::api::Decisions>().ensure_after_startup(state);
}

/// Windows range toute nouvelle icône sous « ^ ». Alfred demande une fois qu’elle reste près de l’heure ; s’il la range
/// ensuite, l’utilisateur décide.
#[cfg(windows)]
fn keep_icon_visible(state: &Arc<AppState>) {
    let state = state.clone();
    std::thread::spawn(move || {
        let done = state.app_db.lock().ok().and_then(|db| crate::kernel::app_db::get_setting(&db, PROMOTED_SETTING).ok().flatten()).is_some();
        adapters::promotion::promote_once(done, || {
            if let Ok(db) = state.app_db.lock() {
                let _ = crate::kernel::app_db::set_setting(&db, PROMOTED_SETTING, &json!(true));
            }
        });
    });
}
