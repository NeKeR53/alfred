//! Trace des échanges entre agents dans le fil d’Alfred (AP-16, `docs/agents-et-pastille.md`) : chaque question,
//! information ou réponse entre agents (`ask_agent`, `tell_agent`), chaque demande de mission (`request_mission`) et
//! chaque compte rendu de mission laisse une ligne courte, repliée, dans le fil d’Alfred (« Veille → Compta ·
//! Question », le texte au dépli).
//!
//! Une trace ne réveille personne : elle est gardée dans la base de l’espace et annoncée par `roster:trace`, que seule
//! la vue du fil d’Alfred écoute pour se relire. Aucun message n’est envoyé, aucun tour d’agent ne part. Le message
//! lui-même, quand il en faut un (la question pour l’agent visé, la demande pour Alfred), passe par la file des échanges
//! (`agent_roster::claim_lateral`), à part.

use std::sync::Arc;

use rusqlite::{params, Connection};
use serde_json::{json, Value};

use crate::error::{opt_arg, AppResult};
use crate::space::Space;
use crate::state::AppState;

/// Ce que la vue du fil d’Alfred écoute pour relire les traces.
pub const EVENT: &str = "roster:trace";
/// Traces gardées au plus : les plus anciennes partent.
const KEPT: i64 = 500;
/// Traces rendues au plus par une lecture.
const MAX_READ: usize = 200;

/// Celui qui fait un travail sans agent de métier : un délégué d’Alfred.
pub const WORKER: &str = "worker";

/// Nature d’une trace, celle que la vue montre (`AgentMessage` de socle-ui).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Question,
    Information,
    Answer,
    MissionRequest,
    MissionReport,
    /// Travail qu’Alfred confie, à un agent ou à un worker (AP-46).
    Mission,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Question => "question",
            Kind::Information => "information",
            Kind::Answer => "answer",
            Kind::MissionRequest => "missionRequest",
            Kind::MissionReport => "missionReport",
            Kind::Mission => "mission",
        }
    }
}

fn open(space: &Space) -> AppResult<Connection> {
    let db = crate::space_db::open(space)?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS _alfred_agent_traces (
           id TEXT PRIMARY KEY, at INTEGER NOT NULL, kind TEXT NOT NULL, from_agent TEXT NOT NULL, to_agent TEXT NOT NULL,
           text TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS _alfred_agent_traces_at ON _alfred_agent_traces (at);",
    )?;
    Ok(db)
}

fn write(space: &Space, kind: Kind, from: &str, to: &str, text: &str) -> AppResult<String> {
    let db = open(space)?;
    let id = uuid::Uuid::new_v4().to_string();
    let at = chrono::Utc::now().timestamp_millis();
    db.execute(
        "INSERT INTO _alfred_agent_traces (id, at, kind, from_agent, to_agent, text) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, at, kind.as_str(), from, to, text],
    )?;
    db.execute(
        "DELETE FROM _alfred_agent_traces WHERE id NOT IN (SELECT id FROM _alfred_agent_traces ORDER BY at DESC LIMIT ?1)",
        [KEPT],
    )?;
    Ok(id)
}

/// Laisse une trace dans le fil d’Alfred. Ne fait jamais échouer l’échange qui la laisse : un échec est noté au
/// journal et l’échange continue.
pub fn record(state: &AppState, kind: Kind, from: &str, to: &str, text: &str) {
    let Some(space) = state.try_space() else { return };
    match write(&space, kind, from, to, text) {
        Ok(id) => state.emit(EVENT, json!({ "id": id })),
        Err(error) => log::warn!("Trace d’un échange entre agents non gardée : {}", error.message),
    }
}

/// Dernières traces, de la plus ancienne à la plus récente, avec le nom des agents.
pub fn list(state: &AppState, limit: usize) -> AppResult<Vec<Value>> {
    let Some(space) = state.try_space() else { return Ok(Vec::new()) };
    let db = open(&space)?;
    let names: std::collections::HashMap<String, String> = crate::agent_roster::all(state)?
        .into_iter()
        .map(|agent| (agent.definition.id.clone(), agent.definition.name))
        .collect();
    let name = |id: &str| names.get(id).cloned().unwrap_or_else(|| if id == WORKER { crate::i18n::tr("Worker") } else { id.to_string() });
    let mut statement = db.prepare(
        "SELECT id, at, kind, from_agent, to_agent, text FROM (
           SELECT * FROM _alfred_agent_traces ORDER BY at DESC LIMIT ?1) ORDER BY at",
    )?;
    let rows = statement.query_map([limit.clamp(1, MAX_READ) as i64], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?, row.get::<_, String>(2)?, row.get::<_, String>(3)?, row.get::<_, String>(4)?, row.get::<_, String>(5)?))
    })?;
    let mut traces = Vec::new();
    for row in rows {
        let (id, at, kind, from, to, text) = row?;
        traces.push(json!({
            "id": id, "at": at, "kind": kind,
            "from": from, "fromName": name(&from), "to": to, "toName": name(&to),
            "text": text,
        }));
    }
    Ok(traces)
}

/// `roster.traces` : lecture de la base de l’espace, hors des fils d’exécution.
pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if command != "roster.traces" {
        return None;
    }
    let limit = match opt_arg::<usize>(args, "limit") {
        Ok(limit) => limit.unwrap_or(100),
        Err(error) => return Some(Err(error)),
    };
    let worker = state.clone();
    Some(crate::vault::blocking(move || list(&worker, limit).map(Value::from)).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clients::testing::test_state;

    /// Chaque échange entre agents (question, réponse, information, demande de mission, compte rendu) laisse une trace
    /// dans le fil d’Alfred, sans rien lui envoyer : aucun message pour Alfred dans la file des échanges, donc aucun tour.
    #[tokio::test(flavor = "multi_thread")]
    async fn every_exchange_leaves_a_trace_without_waking_alfred() {
        let (state, _dir) = test_state();
        let mut ids = Vec::new();
        for (name, conversation) in [("Veille", "c-veille"), ("Compta", "c-compta")] {
            let saved = crate::agent_roster::save_by_user(&state, &json!({ "name": name, "mission": "Suit les devis." })).unwrap();
            let id = saved["id"].as_str().unwrap().to_string();
            crate::agent_roster::bind(&state, conversation, &id).unwrap();
            ids.push(id);
        }
        let (veille, compta) = (ids[0].clone(), ids[1].clone());
        let run = |conversation: &'static str, name: &'static str, args: Value| {
            let state = state.clone();
            async move { crate::agent_tools::run_tool(&state, conversation, name, &args).await }
        };
        let asked = run("c-veille", "ask_agent", json!({ "agent": compta, "question": "Quel est le montant du devis X ?" })).await.unwrap();
        let question = asked["id"].as_str().unwrap().to_string();
        let claimed = crate::agent_roster::claim_lateral(&state).unwrap();
        run("c-compta", "tell_agent", json!({ "agent": veille, "text": "1 200 €.", "replyTo": question })).await.unwrap();
        run("c-compta", "tell_agent", json!({ "agent": veille, "text": "Le client a déménagé." })).await.unwrap();
        run("c-veille", "request_mission", json!({ "agent": compta, "mission": "Relancer le devis X.", "reason": "Impayé." })).await.unwrap();
        // Aucun des messages déposés (question, réponse, information) ne va à Alfred ; seule la demande de mission, qui
        // attend sa décision, va dans son fil.
        let mut delivered = claimed.as_array().unwrap().clone();
        delivered.extend(crate::agent_roster::claim_lateral(&state).unwrap().as_array().unwrap().iter().cloned());
        let to_alfred: Vec<&Value> = delivered.iter().filter(|message| message["agent"] == "alfred").collect();
        assert_eq!(to_alfred.len(), 1, "{delivered:?}");
        assert!(to_alfred[0]["text"].as_str().unwrap().starts_with("[Demande de mission"));

        let traces = list(&state, 100).unwrap();
        let kinds: Vec<&str> = traces.iter().map(|trace| trace["kind"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["question", "answer", "information", "missionRequest"]);
        assert_eq!(traces[0]["fromName"], "Veille");
        assert_eq!(traces[0]["toName"], "Compta");
        assert_eq!(traces[0]["text"], "Quel est le montant du devis X ?");
        assert_eq!(traces[3]["to"], "alfred");
        assert!(traces[3]["text"].as_str().unwrap().contains("Pour Compta : Relancer le devis X."));

        // Compte rendu de la mission : une trace de plus, rien d’autre.
        crate::agent_roster::send_to_agent(&state, "c-alfred", &json!({ "agent": compta, "mission": "Relancer le devis X." })).unwrap();
        let task = crate::agents::delegation::claim(&state, None, &[], &[]).unwrap()[0]["id"].as_str().unwrap().to_string();
        crate::agents::delegation::report(&state, &task, &json!({ "status": "success", "summary": "Relance envoyée." }), "").unwrap();
        let last = list(&state, 1).unwrap();
        assert_eq!(last[0]["kind"], "missionReport");
        assert_eq!(last[0]["from"], compta);
        assert!(last[0]["text"].as_str().unwrap().contains("Relance envoyée."));
        // `roster.traces` : la même lecture, pour la vue du fil d’Alfred.
        let read = crate::clients::testing::invoke(&state, "roster.traces", json!({ "limit": 2 })).await.unwrap();
        assert_eq!(read.as_array().unwrap().len(), 2);
    }
}
