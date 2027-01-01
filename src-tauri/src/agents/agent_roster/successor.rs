//! Qui reprend un agent retiré.

use super::card::lock_db;
use crate::agents::api::built_in_id;
use crate::agents::api::scripts::agent_dir;
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;
use crate::kernel::space::valid_id;
use crate::agents::adapters::agent_cards as cards;
use crate::agents::adapters::agent_trash_store as store;

/// L’agent qui reprend `id` s’il a été retiré avec un repreneur ; `id` sinon. Un script qui lance encore l’ancien nom
/// continue ainsi sans être réécrit.
pub(crate) fn successor(state: &AppState, id: &str) -> String {
    let read = || -> AppResult<Option<String>> {
        if built_in_id(id) || !valid_id(id) {
            return Ok(None);
        }
        let space = state.space()?;
        if cards::has_card(&agent_dir(&space, id)) {
            return Ok(None);
        }
        let db = lock_db(state)?;
        store::create_table(&db)?;
        store::heir_of(&db, &space.key(), id)
    };
    read().ok().flatten().unwrap_or_else(|| id.to_string())
}
