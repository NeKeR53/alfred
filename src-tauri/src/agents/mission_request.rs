//! La demande d’un agent à Alfred (AP-16, AP-94) : ce qu’elle garde et le message qu’Alfred reçoit. La décision est
//! dans `agent_missions.rs`.

use serde_json::{json, Value};

use crate::agents::adapters::agent_missions_store::{self as store, open, read};
use crate::agents::agent_roster::ALFRED;
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::state::AppState;

const MAX_MISSION: usize = 4_000;
const MAX_REASON: usize = 1_000;

/// Une demande de mission gardée.
#[derive(Debug, Clone)]
pub(super) struct Request {
    pub(super) id: String,
    pub(super) from: String,
    /// Vide pour une demande d’un passage d’automatisation : personne à qui répondre (AP-94).
    pub(super) from_conversation: String,
    /// Vide : Alfred choisit l’agent (AP-94).
    pub(super) to: String,
    pub(super) mission: String,
    pub(super) reason: String,
    /// `pending`, `asked` (posée à l’utilisateur), `accepted`, `declined`.
    pub(super) status: String,
}

pub(super) fn trimmed(text: &str) -> String {
    text.replace("\r\n", "\n").trim().to_string()
}

pub(super) fn name_of(state: &AppState, id: &str) -> String {
    crate::agents::agent_roster::find(state, id).ok().flatten().map(|agent| agent.definition.name).unwrap_or_else(|| id.to_string())
}

/// La demande de mission d’un agent qui n’est pas Alfred : gardée, puis déposée dans le fil d’Alfred.
pub(crate) fn ask_alfred(state: &AppState, conversation: &str, args: &Value) -> AppResult<Value> {
    let from = crate::agents::agent_roster::agent_of(state, conversation);
    // `alfred` ou rien : Alfred choisit l’agent qui convient (AP-94).
    let to = opt_arg::<String>(args, "agent")?.map(|agent| agent.trim().to_string()).filter(|agent| !agent.is_empty() && agent != ALFRED);
    if to.as_deref() == Some(from.as_str()) {
        return Err(AppError::new("Un agent ne se demande pas de mission à lui-même : fais ce travail."));
    }
    let target = to.as_deref().map(|to| crate::agents::agent_roster::usable(state, to)).transpose()?;
    let to = to.unwrap_or_default();
    let target_name = target.as_ref().map(|target| target.definition.name.clone());
    let mission = trimmed(&arg::<String>(args, "mission")?);
    if mission.is_empty() || mission.chars().count() > MAX_MISSION {
        return Err(AppError::new("La mission demandée compte de 1 à 4 000 caractères."));
    }
    let reason = trimmed(&arg::<String>(args, "reason")?);
    if reason.is_empty() || reason.chars().count() > MAX_REASON {
        return Err(AppError::new("La raison d’une demande de mission compte de 1 à 1 000 caractères."));
    }
    let space = state.space()?;
    let id = uuid::Uuid::new_v4().to_string();
    // Un passage d’automatisation finit son tour : la réponse d’Alfred ne doit pas le relancer.
    let passage = crate::kernel::conversation_scope::plain_passage_of(state, conversation);
    // Un délégué non plus : la réponse va à la conversation en haut de la chaîne.
    let root = crate::agents::delegation::root_coordinator(state, conversation);
    let conversation = root.as_deref().unwrap_or(conversation);
    store::insert_pending(&open(&space)?, &id, &from, if passage { "" } else { conversation }, &to, &mission, &reason)?;
    // Dans la file des échanges, déposée dans le fil d’Alfred.
    crate::agents::agent_roster::queue_lateral(state, &id, &from, conversation, if to.is_empty() { ALFRED } else { &to }, "mission", &mission, None)?;
    let whom = target_name.clone().unwrap_or_else(|| "l’agent qui convient".to_string());
    crate::agents::agent_traces::record(
        state,
        crate::agents::agent_traces::Kind::MissionRequest,
        &from,
        ALFRED,
        &format!("Pour {whom} : {mission}\nRaison : {reason}"),
    );
    // Sans agent nommé : « pour alfred », qui choisira.
    let summary = crate::kernel::i18n::fr(format!("{from} → {ALFRED} : demande de mission pour {to}", to = if to.is_empty() { ALFRED } else { &to }));
    state.port::<dyn crate::functions::api::Functions>().record(state, crate::functions::api::Line { kind: "agent", subject: &format!("agent:{from}"), ok: true, duration_ms: None, summary: &summary, detail: None });
    let next = if passage {
        format!("Demande transmise à Alfred : il la confie à {whom} et rend compte à l’utilisateur. Ne fais pas ce travail toi-même ; dis dans ta réponse qu’Alfred s’en charge, puis termine ton tour.")
    } else {
        format!("Demande transmise à Alfred : il la confie à {whom} et rend compte. Sa décision arrivera plus tard, comme un message : termine ton tour, sans faire ce travail toi-même.")
    };
    Ok(json!({ "id": id, "next": next }))
}

/// Message déposé dans le fil d’Alfred pour la demande `id` : la demande, la charte de l’agent visé, et la règle.
pub fn message_for_alfred(state: &AppState, id: &str) -> Option<String> {
    let space = state.space().ok()?;
    let request = read(&open(&space).ok()?, id).ok()??;
    if request.to.is_empty() {
        // AP-94 : Alfred choisit l’agent, ou le crée selon ses règles.
        return Some(format!(
            "[Demande de mission de {from_name} ({from}), identifiant {id}]\n{mission}\nRaison : {reason}\n\nC’est une demande de l’utilisateur (AP-93). Choisis l’agent qui la couvre (`alfred agents`) ; s’il n’existe pas, crée-le selon tes règles. Puis `alfred decide_mission --request {id} --decision confier --agent <id>`. Ne fais pas la mission toi-même. {REPORT}",
            from_name = name_of(state, &request.from),
            from = request.from,
            mission = request.mission,
            reason = request.reason,
        ));
    }
    let target = crate::agents::agent_roster::find(state, &request.to).ok().flatten()?;
    let definition = &target.definition;
    Some(format!(
        "[Demande de mission de {from_name} ({from}), identifiant {id}]\nPour {to_name} ({to}) : {mission}\nRaison : {reason}\n\nCharte de {to_name} : « {charter} ».\n\nC’est une demande de l’utilisateur (AP-93) : confie-la, `alfred decide_mission --request {id} --decision confier` (`--agent <id>` si un autre agent la couvre mieux). `--decision demander` seulement si ta conversation est en « Accord à chaque action » (l’utilisateur tranche dans la pastille) ; `--decision refuser --reason \"…\"` seulement si l’utilisateur a dit de ne pas le faire. Ne fais pas la mission toi-même. {REPORT}",
        from_name = name_of(state, &request.from),
        from = request.from,
        to_name = definition.name,
        to = request.to,
        mission = request.mission,
        reason = request.reason,
        charter = definition.mission,
    ))
}

/// Ce qu’Alfred fait au retour du compte rendu (AP-94).
const REPORT: &str = "Quand son compte rendu revient, rends compte à l’utilisateur ; si la demande est venue par un canal du demandeur (Telegram, iMessage…), confie-lui aussi la réponse à y renvoyer (`send_to_agent`).";
