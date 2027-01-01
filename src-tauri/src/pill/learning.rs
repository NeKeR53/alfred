//! Les gestes mal compris que la pastille apprend, en arrière-plan.



use super::lesson::{Noted, Lesson};
use std::sync::Arc;





use super::{consent};

use crate::ai::api::{Decisions, Entry, Gesture, GestureDone, Named, Routing, Status, GESTURE_ID, GESTURE_MAX_WORDS};
use crate::kernel::state::AppState;

/// Range ce que les derniers mots ont appris, et note les gestes faits, en arrière-plan : la pastille n’attend pas.
pub(super) fn learn_later(state: &Arc<AppState>) {
    let (lessons, noted) = {
        let mut pill = super::pill();
        (std::mem::take(&mut pill.lessons), std::mem::take(&mut pill.noted))
    };
    if lessons.is_empty() && noted.is_empty() {
        return;
    }
    let state = state.clone();
    super::background(async move {
        for noted in noted {
            crate::kernel::blocking::run(|| note(&state, noted));
        }
        for lesson in &lessons {
            learn(&state, lesson);
        }
    });
}

/// Une ligne du journal de l’aiguilleur : le fil d’Alfred la montre à son heure.
pub(super) fn note(state: &AppState, noted: Noted) {
    match noted {
        Noted::Made { id, at, text, gesture, conversation } => {
            // Alfred demandait : la ligne n’a pas d’autre agent à nommer.
            let agent = super::other_leader(state, &conversation).map(|(id, name)| Named { id, name });
            let gesture = Some(GestureDone { id: gesture.id().into(), agent });
            state.port::<dyn Routing>().journal_add(state, Entry { gesture, ..Entry::new(&id, at, &text, Status::Gesture) });
        }
        Noted::TakenBack(id) => state.port::<dyn Routing>().journal_refused(state, &id),
    }
}

/// Un accord retenu, déplacé ou nié n’apprend rien : Laya doit rester prudente devant ces mots.
pub(super) fn learn(state: &AppState, lesson: &Lesson) -> bool {
    let text = lesson.text.trim();
    let risky = lesson.gesture == Gesture::Agree && !consent::is_plain(text);
    if risky || text.chars().count() > GESTURE_MAX_WORDS || text.contains('\n') {
        return false;
    }
    match crate::kernel::blocking::run(|| state.port::<dyn Decisions>().learn(state, GESTURE_ID, text, lesson.gesture.id(), lesson.source)) {
        Ok(_) => true,
        Err(error) => {
            log::warn!("Geste non appris : {}", error.message);
            false
        }
    }
}
