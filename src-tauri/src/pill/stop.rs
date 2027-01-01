//! Arrêter ce qui tourne dans la pastille.

use std::sync::Arc;

use super::{meeting, pill, ties, Phase};
use crate::kernel::state::AppState;

/// Finit ce qui tourne dans la pastille : réponse en réunion (AP-13), dictée. La voix se
/// tait dans tous les cas (AP-11). `true` : l’étape finie a déjà changé l’état.
pub(super) async fn stop_what_runs(state: &Arc<AppState>) -> bool {
    let stopped = meeting::stop();
    let listening = pill().phase == Phase::Listening;
    ties::stop_voice().await;
    if listening && !stopped {
        let _ = state.port::<dyn crate::voice::api::Microphone>().cancel(state, crate::voice::api::PILL_OWNER).await;
    }
    stopped
}
