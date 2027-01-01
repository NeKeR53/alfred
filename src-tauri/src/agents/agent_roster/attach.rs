//! `attach_module` : un module attaché à une fiche, ou détaché.

use crate::agents::agent_modules::checked;
use serde_json::{json, Value};

use crate::agents::api::built_in_id;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

/// `attach_module` : attache un module à un agent, ou le détache, tout de suite et sans carte.
pub fn attach(state: &AppState, conversation: &str, args: &Value) -> AppResult<Value> {
    let agent: String = crate::kernel::error::arg(args, "agent")?;
    if built_in_id(&agent) {
        return Err(AppError::new("Alfred et Builder n’ont pas de fiche : ils ont déjà tous les modules."));
    }
    let mut modules = crate::agents::agent_roster::usable(state, &agent)?.definition.modules;
    let asked = checked(&state.space()?, &[crate::kernel::error::arg(args, "module")?], &modules)?;
    if crate::kernel::error::opt_arg::<bool>(args, "detach")?.unwrap_or(false) {
        modules.retain(|module| !asked.contains(module));
    } else {
        modules.extend(asked);
    }
    crate::agents::agent_roster::propose(state, conversation, &json!({ "id": agent, "modules": modules }))
}
