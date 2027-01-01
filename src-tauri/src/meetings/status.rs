//! Dire ce qui arrive à une réunion : son état, un avertissement, un changement.

use serde_json::json;

use super::adapters::store;
use super::live::{self, CHANGED};
use super::stored::{db, meeting_of};
use crate::kernel::state::AppState;
use crate::meetings::api::MeetingScreen;

pub(super) fn changed(state: &AppState, id: &str) {
    live::emit(state, CHANGED, json!({ "id": id }));
    state.port::<dyn MeetingScreen>().meeting_changed(state, id);
}

pub(super) fn set_status(state: &AppState, id: &str, status: &str, error: Option<&str>) {
    if let Ok(db) = db(state) {
        let _ = store::set_status(&db, id, status, error);
    }
    changed(state, id);
}

pub(super) fn add_notice(state: &AppState, id: &str, notice: &str) {
    if let Ok(db) = db(state) {
        let current: Option<String> = meeting_of(&db, id).ok().and_then(|m| m["notice"].as_str().map(str::to_string));
        let text = match current {
            Some(current) if current.contains(notice) => current,
            Some(current) => format!("{current}\n{notice}"),
            None => notice.to_string(),
        };
        let _ = store::set_notice(&db, id, Some(&text));
    }
    changed(state, id);
}
