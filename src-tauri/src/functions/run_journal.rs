//! Le journal d’exécution : la ligne écrite, et l’appel qui ne note pas ses réussites.

use serde_json::Value;

use crate::kernel::app_db::{self, JournalEntry};
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

#[track_caller]
pub(super) fn db(state: &AppState) -> AppResult<crate::kernel::held::Guard<'_, crate::kernel::Base>> {
    state.app_db()
}

tokio::task_local! {
    static WITHOUT_SUCCESS: ();
}

pub(super) fn keeps_quiet() -> bool {
    WITHOUT_SUCCESS.try_with(|_| ()).is_ok()
}

/// Mène `work` ; avec `quiet`, une réussite ne s’écrit pas au Journal, un échec toujours (`schedules.rs`).
pub async fn without_success<F: std::future::Future>(quiet: bool, work: F) -> F::Output {
    if quiet { WITHOUT_SUCCESS.scope((), work).await } else { work.await }
}

/// Écrit une ligne au journal d’exécution de l’espace ouvert.
pub fn journal(
    state: &AppState,
    kind: &str,
    subject: &str,
    ok: bool,
    duration_ms: Option<u64>,
    summary: &str,
    detail: Option<&Value>,
) {
    if ok && keeps_quiet() {
        return;
    }
    let Ok(space) = state.space().map(|space| space.key()) else { return };
    let entry = JournalEntry { space: &space, kind, subject, status: if ok { "ok" } else { "error" }, duration_ms, summary, detail };
    // Un passage d’écoute ne s’écrit que s’il a agi ou échoué (A-35).
    if crate::kernel::listening_pass::hold(&entry) {
        return;
    }
    if let Ok(db) = db(state) {
        let _ = app_db::record_journal(&db, &entry);
    }
    state.emit("journal:changed", Value::Null);
}
