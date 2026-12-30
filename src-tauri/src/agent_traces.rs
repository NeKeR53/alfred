//! Trace des échanges entre agents dans le fil d’Alfred (AP-16, `docs/agents-et-pastille.md`) : chaque question,
//! information ou réponse entre agents (`ask_agent`, `tell_agent`), chaque demande de mission (`request_mission`) et
//! chaque compte rendu de mission laisse une ligne courte, repliée, dans le fil d’Alfred (« Veille → Compta ·
//! Question », le texte au dépli).
//!
//! AP-159 : une question posée par `ask_user` (`asked`) et une phrase dite que rien n’écrit (`spoken`) se lisent comme
//! des messages d’Alfred. Une question se lit aussi dans la conversation qui l’a posée, pour un autre fil qu’Alfred.
//!
//! Une trace ne réveille personne : elle est gardée dans la base de l’espace et annoncée par `roster:trace`, que seule
//! la vue du fil d’Alfred écoute pour se relire. Aucun message n’est envoyé, aucun tour d’agent ne part. Le message
//! lui-même, quand il en faut un (la question pour l’agent visé, la demande pour Alfred), passe par la file des échanges
//! (`agent_roster::claim_lateral`), à part.

use std::sync::Arc;

use rusqlite::{params, Connection};
use serde_json::{json, Value};

use crate::error::{opt_arg, AppResult};
use crate::space::types::Space;
use crate::state::AppState;

/// Ce que la vue du fil d’Alfred écoute pour relire les traces.
pub const EVENT: &str = "roster:trace";
/// Traces gardées au plus : les plus anciennes partent.
const KEPT: i64 = 500;
/// Traces rendues au plus par une lecture.
const MAX_READ: usize = 200;

/// Celui qui fait un travail sans agent de métier : un délégué d’Alfred.
pub const WORKER: &str = "worker";
/// Celui à qui parle la voix.
pub const USER: &str = "user";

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
    /// Phrase dite à voix haute à l’utilisateur (AP-66), écrite nulle part ailleurs.
    Spoken,
    /// Question posée à l’utilisateur par `ask_user` (AP-159).
    Asked,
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
            Kind::Spoken => "spoken",
            Kind::Asked => "asked",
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
    // D’où vient la trace (AP-66), la conversation d’une question et sa forme dite (AP-159) : absentes des bases d’avant.
    for column in ["source", "conversation", "say"] {
        let probe = format!("SELECT {column} FROM _alfred_agent_traces LIMIT 0");
        if db.prepare(&probe).is_err() {
            if let Err(error) = db.execute_batch(&format!("ALTER TABLE _alfred_agent_traces ADD COLUMN {column} TEXT;")) {
                // Une autre lecture a pu l’ajouter entre-temps.
                db.prepare(&probe).map_err(|_| error)?;
            }
        }
    }
    Ok(db)
}

/// Une trace à écrire.
struct Entry<'a> {
    id: &'a str,
    kind: Kind,
    from: &'a str,
    to: &'a str,
    text: &'a str,
    source: Option<&'a str>,
    /// La conversation où la question attend sa réponse (AP-159).
    conversation: Option<&'a str>,
}

fn write(space: &Space, entry: &Entry<'_>) -> AppResult<()> {
    let db = open(space)?;
    let at = chrono::Utc::now().timestamp_millis();
    let Entry { id, kind, from, to, text, source, conversation } = entry;
    db.execute(
        "INSERT INTO _alfred_agent_traces (id, at, kind, from_agent, to_agent, text, source, conversation)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![id, at, kind.as_str(), from, to, text, source, conversation],
    )?;
    db.execute(
        "DELETE FROM _alfred_agent_traces WHERE id NOT IN (SELECT id FROM _alfred_agent_traces ORDER BY at DESC LIMIT ?1)",
        [KEPT],
    )?;
    Ok(())
}

fn keep(state: &AppState, entry: Entry<'_>) {
    let Some(space) = state.try_space() else { return };
    match write(&space, &entry) {
        Ok(()) => state.emit(EVENT, json!({ "id": entry.id })),
        Err(error) => log::warn!("Trace d’un échange entre agents non gardée : {}", error.message),
    }
}

/// Laisse une trace dans le fil d’Alfred. Ne fait jamais échouer l’échange qui la laisse : un échec est noté au
/// journal et l’échange continue.
pub fn record(state: &AppState, kind: Kind, from: &str, to: &str, text: &str) {
    record_from(state, kind, from, to, text, None);
}

/// Comme [`record`], avec ce qui l’a déclenchée (« Automatisation « Relevé des mails » », AP-66).
pub fn record_from(state: &AppState, kind: Kind, from: &str, to: &str, text: &str, source: Option<&str>) {
    record_as(state, &uuid::Uuid::new_v4().to_string(), kind, from, to, text, source);
}

/// Comme [`record_from`], sous un identifiant déjà connu de l’appelant (journal de l’aiguilleur, AP-91).
pub fn record_as(state: &AppState, id: &str, kind: Kind, from: &str, to: &str, text: &str, source: Option<&str>) {
    keep(state, Entry { id, kind, from, to, text, source, conversation: None });
}

/// Écrit dans le fil la question que `from` pose dans `conversation` (AP-159), en Markdown.
pub fn record_asked(state: &AppState, from: &str, conversation: &str, text: &str, source: Option<&str>) {
    let id = uuid::Uuid::new_v4().to_string();
    keep(state, Entry { id: &id, kind: Kind::Asked, from, to: USER, text, source, conversation: Some(conversation) });
}

/// Une question d’Alfred posée hors de son fil n’y paraît pas ; celle d’un autre agent y paraît (AP-159).
fn in_alfred_thread(state: &AppState, from: &str, conversation: Option<&str>) -> bool {
    from != crate::agent_roster::ALFRED
        || conversation.is_none_or(|conversation| crate::pill::in_alfred_thread(state, conversation))
}

/// Les questions posées depuis `since` qui se lisent dans le fil d’Alfred : leur identifiant et leur texte.
pub fn asked_since(state: &AppState, since: i64) -> AppResult<Vec<(String, String)>> {
    let Some(space) = state.try_space() else { return Ok(Vec::new()) };
    let db = open(&space)?;
    let mut statement = db.prepare(
        "SELECT id, text, from_agent, conversation FROM _alfred_agent_traces WHERE kind = ?1 AND at >= ?2 ORDER BY at",
    )?;
    let rows = statement
        .query_map(params![Kind::Asked.as_str(), since], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?, row.get::<_, Option<String>>(3)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows
        .into_iter()
        .filter(|(_, _, from, conversation)| in_alfred_thread(state, from, conversation.as_deref()))
        .map(|(id, text, _, _)| (id, text))
        .collect())
}

/// La question `id` a été dite, sous cette forme : elle reste surlignée après un redémarrage (AP-159).
pub fn mark_said(state: &AppState, id: &str, say: &str) -> AppResult<()> {
    let Some(space) = state.try_space() else { return Ok(()) };
    let db = open(&space)?;
    if db.execute("UPDATE _alfred_agent_traces SET say = ?2 WHERE id = ?1 AND say IS NULL", params![id, say])? > 0 {
        state.emit(EVENT, json!({ "id": id }));
    }
    Ok(())
}

/// Dernières traces du fil d’Alfred, de la plus ancienne à la plus récente, avec le nom des agents.
#[cfg(test)]
pub(crate) fn list(state: &AppState, limit: usize) -> AppResult<Vec<Value>> {
    list_for(state, limit, None)
}

struct Row {
    id: String,
    at: i64,
    kind: String,
    from: String,
    to: String,
    text: String,
    source: Option<String>,
    conversation: Option<String>,
    say: Option<String>,
}

/// Sans `conversation` : le fil d’Alfred. Avec : les seules questions posées dans cette conversation, et celles des
/// passages de son agent, s’il n’est pas Alfred (AP-159).
pub fn list_for(state: &AppState, limit: usize, conversation: Option<&str>) -> AppResult<Vec<Value>> {
    let Some(space) = state.try_space() else { return Ok(Vec::new()) };
    let db = open(&space)?;
    let names: std::collections::HashMap<String, String> = crate::agent_roster::all(state)?
        .into_iter()
        .map(|agent| (agent.definition.id.clone(), agent.definition.name))
        .collect();
    let name = |id: &str| names.get(id).cloned().unwrap_or_else(|| match id {
        WORKER => crate::i18n::tr("Worker"),
        _ => id.to_string(),
    });
    let mut statement = db.prepare(
        "SELECT id, at, kind, from_agent, to_agent, text, source, conversation, say
         FROM _alfred_agent_traces ORDER BY at DESC, rowid DESC",
    )?;
    let rows = statement.query_map([], |row| {
        Ok(Row {
            id: row.get(0)?,
            at: row.get(1)?,
            kind: row.get(2)?,
            from: row.get(3)?,
            to: row.get(4)?,
            text: row.get(5)?,
            source: row.get(6)?,
            conversation: row.get(7)?,
            say: row.get(8)?,
        })
    })?;
    // Les passages d’un autre agent posent dans `agent:<id>` : son fil les montre.
    let passages = conversation
        .map(|conversation| crate::agent_roster::agent_of(state, conversation))
        .filter(|agent| agent != crate::agent_roster::ALFRED)
        .map(|agent| format!("{}{agent}", crate::pill::tell::AGENT_TARGET));
    let mut traces = Vec::new();
    for row in rows {
        let row = row?;
        let asked = row.kind == Kind::Asked.as_str();
        let shown = match conversation {
            Some(wanted) => asked && row.conversation.as_deref().is_some_and(|known| known == wanted || Some(known) == passages.as_deref()),
            None => !asked || in_alfred_thread(state, &row.from, row.conversation.as_deref()),
        };
        if !shown {
            continue;
        }
        let Row { id, at, kind, from, to, text, source, conversation, say } = row;
        traces.push(json!({
            "id": id, "at": at, "kind": kind,
            "from": from, "fromName": name(&from), "to": to, "toName": name(&to),
            "text": text, "source": source, "conversation": conversation, "say": say,
        }));
        if traces.len() >= limit.clamp(1, MAX_READ) {
            break;
        }
    }
    traces.reverse();
    Ok(traces)
}

/// `roster.traces` : lecture de la base de l’espace, hors des fils d’exécution.
pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if command != "roster.traces" {
        return None;
    }
    let read = || Ok::<_, crate::error::AppError>((opt_arg::<usize>(args, "limit")?, opt_arg::<String>(args, "conversation")?));
    let (limit, conversation) = match read() {
        Ok(read) => read,
        Err(error) => return Some(Err(error)),
    };
    let worker = state.clone();
    let limit = limit.unwrap_or(100);
    Some(crate::vault::blocking(move || list_for(&worker, limit, conversation.as_deref()).map(Value::from)).await)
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
        let claimed = crate::agent_roster::deliver_lateral_for_test(&state);
        run("c-compta", "tell_agent", json!({ "agent": veille, "text": "1 200 €.", "replyTo": question })).await.unwrap();
        run("c-compta", "tell_agent", json!({ "agent": veille, "text": "Le client a déménagé." })).await.unwrap();
        run("c-veille", "request_mission", json!({ "agent": compta, "mission": "Relancer le devis X.", "reason": "Impayé." })).await.unwrap();
        // Aucun des messages déposés (question, réponse, information) ne va à Alfred ; seule la demande de mission, qui
        // attend sa décision, va dans son fil.
        let mut delivered = claimed.as_array().unwrap().clone();
        delivered.extend(crate::agent_roster::deliver_lateral_for_test(&state).as_array().unwrap().iter().cloned());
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

    /// Une base d’avant, sans les colonnes d’AP-66 ni d’AP-159 : ses traces se lisent, et une question s’y ajoute. Une
    /// question d’Alfred posée hors de son fil (délégué) n’y paraît pas.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_older_base_is_read_without_loss() {
        let (state, _dir) = test_state();
        let space = state.space().unwrap();
        crate::space_db::open(&space)
            .unwrap()
            .execute_batch(
                "CREATE TABLE _alfred_agent_traces (
                   id TEXT PRIMARY KEY, at INTEGER NOT NULL, kind TEXT NOT NULL, from_agent TEXT NOT NULL,
                   to_agent TEXT NOT NULL, text TEXT NOT NULL);
                 INSERT INTO _alfred_agent_traces VALUES ('v', 1, 'spoken', 'alfred', 'user', 'Ancienne.');",
            )
            .unwrap();
        record_asked(&state, "alfred", "fil", "Je continue ?", None);
        let traces = list(&state, 10).unwrap();
        assert_eq!(traces.len(), 2, "{traces:?}");
        assert_eq!((&traces[0]["text"], &traces[0]["say"], &traces[0]["conversation"]), (&json!("Ancienne."), &Value::Null, &Value::Null));
        assert_eq!(asked_since(&state, 0).unwrap().len(), 1);
        mark_said(&state, traces[1]["id"].as_str().unwrap(), "Je continue ?").unwrap();
        assert_eq!(list(&state, 10).unwrap()[1]["say"], "Je continue ?");
    }
}
