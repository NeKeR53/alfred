//! La correction qu’une revue apporte à l’automatisation revue (A-29).

use crate::agents::api::Runs;
use crate::kernel::error::{AppResult, opt_arg};
use crate::kernel::state::AppState;
use serde_json::{Value, json};
use super::adapters::store::lock_db;
use super::commands::{from_args, save};
use super::definition::existing;
use super::journal::log_line;

/// Correction de la revue (outil `create_automation` dans le périmètre `automatisation:<id>:revue`) : vérifiée comme
/// une création, puis appliquée tout de suite dans tout mode (2026-12-22, `docs/garde-fous.md`). La version d’avant
/// reste au Journal.
pub fn apply_correction(state: &AppState, reviewer: &str, reviewed: &str, args: &Value) -> AppResult<Value> {
    // La raison va au Journal ; absente, elle ne retient pas la correction.
    let reason: String = opt_arg::<String>(args, "reason")?.unwrap_or_default().trim().chars().take(300).collect();
    let kept = state.port::<dyn Runs>();
    let space = state.space()?;
    let (previous, candidate) = {
        let db = lock_db(state)?;
        let previous = existing(&db, &space.key(), reviewed)?;
        let mut candidate = from_args(args, Some(&previous), "agent", &[])?;
        candidate.action.qualify_scripts(kept.as_ref(), &space, reviewer);
        (previous, candidate)
    };
    if candidate.fingerprint(kept.as_ref(), &space) == previous.fingerprint(kept.as_ref(), &space) && candidate.name == previous.name && candidate.supervision == previous.supervision {
        return Ok(json!({ "status": "unchanged", "next": "La correction ne change rien : l’automatisation garde son état." }));
    }
    save(state, &json!({
        "id": reviewed,
        "name": candidate.name,
        "action": candidate.action,
        "trigger": candidate.trigger,
        "owner": candidate.owner,
        "supervision": candidate.supervision,
    }))?;
    let before = json!({ "name": previous.name, "action": previous.action, "trigger": previous.trigger, "supervision": previous.supervision });
    let title = crate::kernel::i18n::fr(format!("Correction appliquée à « {} »", previous.name));
    log_line(state, "agent", &format!("automation:{reviewed}"), true, None, &title, Some(&json!({ "reason": reason, "before": before })));
    state.emit(
        "agent:notice",
        json!({ "title": crate::kernel::i18n::tr(&title), "description": crate::kernel::i18n::tr("La version d’avant reste au Journal.") }),
    );
    Ok(json!({
        "status": "applied",
        "id": reviewed,
        "next": "La correction est appliquée ; la version d’avant reste au Journal. Dis-le dans ton compte rendu.",
    }))
}
