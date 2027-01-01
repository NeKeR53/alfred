//! Laya et la recherche se préparent quand l’utilisateur commence à parler ou à écrire.


use crate::kernel::state::AppState;


use std::sync::Arc;





/// L’utilisateur commence à parler ou à écrire, par n’importe quel chemin : Laya et la recherche se chargent pendant ce
/// temps (AP-91, AP-120). Sa demande ne les attendra pas.
pub(super) fn prepare_to_hear(state: &Arc<AppState>) {
    state.port::<dyn crate::ai::api::Decisions>().ready(state);
    state.port::<dyn crate::functions::api::Embeddings>().warm(state);
}
