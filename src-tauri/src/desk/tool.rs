//! L’outil `desk` des agents : les mêmes ordres, par les mêmes fonctions.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::{machine, make_within, Desk, ACTIONS};
use crate::kernel::error::{arg, opt_arg, AppResult};
use crate::kernel::state::AppState;

/// Un agent attend le vrai résultat.
const PATIENCE: Duration = Duration::from_secs(60);

pub fn definition() -> Value {
    json!({
        "name": "desk",
        "group": "pastille",
        "description": "Commandes de cet ordinateur, sans rien ouvrir d’Alfred : son, minuteurs, rappels, musique, applications, verrouillage, luminosité, capture d’écran, heure, batterie, prochain rendez-vous, silence d’Alfred. `value` : niveau (`volume_set`, `brightness_set`), durée (`timer`, `silence` : « 10 min ») ou heure (`reminder` : « 14:00 », « dans 10 min »). `target` : application (`open`), sujet d’un minuteur ou d’un rappel, ce qu’annule `cancel`. Ex. `alfred desk volume_set 40`, `alfred desk reminder 14:00 \"appeler Paul\"`, `alfred desk open --target Safari`. La réponse donne la phrase (`done`) et, s’il se défait, l’ordre inverse (`undo`).",
        "positional": ["action", "value", "target"],
        "inputSchema": { "type": "object", "required": ["action"], "additionalProperties": false, "properties": {
            "action": { "enum": ACTIONS },
            "value": { "type": "string", "description": "Niveau de 0 à 100, durée ou heure." },
            "target": { "type": "string", "description": "Application, sujet, ou minuteur à annuler." },
        } },
    })
}

pub async fn agent_tool(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let action: String = arg(args, "action")?;
    let value = args.get("value").and_then(|value| value.as_str().map(str::to_string).or_else(|| value.as_i64().map(|value| value.to_string())));
    let target: Option<String> = opt_arg(args, "target")?;
    let order = Desk::from_action(&action, value.as_deref(), target.as_deref())?;
    let done = make_within(state, machine(), order, PATIENCE).await?;
    let mut answer = json!({ "done": done.said });
    if let Some(undo) = done.undo {
        answer["undo"] = undo.spelled();
    }
    Ok(answer)
}
