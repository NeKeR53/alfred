//! Demande de mission (AP-16, `docs/agents-et-pastille.md`) : un agent qui voit qu’un travail relève d’un autre agent
//! le confie lui-même (`send_to_agent`), ou le demande à Alfred, avec l’agent visé, la mission et la raison
//! (`request_mission`).
//!
//! - La demande va dans le fil d’Alfred comme un message : Alfred y décide seul, avec la charte de l’agent visé sous
//!   les yeux. Dans les règles (la mission entre dans la charte de l’agent visé et ne demande aucune action chez un
//!   service qu’il ne peut pas faire sans accord), il la confie (`decide_mission --decision confier` : la mission part
//!   par `send_to_agent`). Hors des règles ou dans le doute, il la pose à l’utilisateur (`--decision demander` : une
//!   carte d’accord dans son fil, doublée dans la pastille, que le cœur applique). Contraire aux règles, il la refuse
//!   (`--decision refuser`, avec la raison).
//! - Le demandeur apprend la décision par une réponse dans sa conversation.
//! - Une demande impossible (agent inconnu, soi-même) rend une erreur, sans déranger Alfred. Rien d’autre n’est
//!   refusé, ni plafonné (AP-101) ; un autre agent qu’Alfred décide aussi, si on le lui demande.
//! - Chaque demande laisse une trace dans le fil d’Alfred (`agent_traces.rs`).
//! - AP-94 : un passage d’automatisation demande aussi (le canal Telegram d’un agent transmet une demande de
//!   l’utilisateur). L’agent visé est facultatif : sans lui, Alfred choisit l’agent qui convient, ou le crée.
//!   Une mission demandée vaut demande de l’utilisateur (AP-93) : Alfred la confie et rend compte. Un passage fini
//!   ne reçoit pas la réponse d’Alfred : elle le relancerait pour rien.

use std::sync::Arc;

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use crate::agents::agent_roster::ALFRED;
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::space::Space;
use crate::kernel::state::AppState;

const MAX_MISSION: usize = 4_000;
const MAX_REASON: usize = 1_000;
const DECISIONS: [&str; 3] = ["confier", "demander", "refuser"];

fn open(space: &Space) -> AppResult<Connection> {
    let db = space.open_database()?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS _alfred_agent_missions (
           id TEXT PRIMARY KEY, from_agent TEXT NOT NULL, from_conversation TEXT NOT NULL, to_agent TEXT NOT NULL,
           mission TEXT NOT NULL, reason TEXT NOT NULL, status TEXT NOT NULL, created_at INTEGER NOT NULL,
           decided_at INTEGER, decision TEXT);",
    )?;
    Ok(db)
}

/// Une demande de mission gardée.
#[derive(Debug, Clone)]
struct Request {
    id: String,
    from: String,
    /// Vide pour une demande d’un passage d’automatisation : personne à qui répondre (AP-94).
    from_conversation: String,
    /// Vide : Alfred choisit l’agent (AP-94).
    to: String,
    mission: String,
    reason: String,
    /// `pending`, `asked` (posée à l’utilisateur), `accepted`, `declined`.
    status: String,
}

fn read(db: &Connection, id: &str) -> AppResult<Option<Request>> {
    Ok(db
        .query_row(
            "SELECT id, from_agent, from_conversation, to_agent, mission, reason, status FROM _alfred_agent_missions WHERE id = ?1",
            [id],
            |row| {
                Ok(Request {
                    id: row.get(0)?,
                    from: row.get(1)?,
                    from_conversation: row.get(2)?,
                    to: row.get(3)?,
                    mission: row.get(4)?,
                    reason: row.get(5)?,
                    status: row.get(6)?,
                })
            },
        )
        .optional()?)
}

fn set_status(db: &Connection, id: &str, status: &str, decision: Option<&str>) -> AppResult<()> {
    db.execute(
        "UPDATE _alfred_agent_missions SET status = ?2, decision = ?3, decided_at = ?4 WHERE id = ?1",
        params![id, status, decision, chrono::Utc::now().timestamp_millis()],
    )?;
    Ok(())
}

fn trimmed(text: &str) -> String {
    text.replace("\r\n", "\n").trim().to_string()
}

fn name_of(state: &AppState, id: &str) -> String {
    crate::agents::agent_roster::find(state, id).ok().flatten().map(|agent| agent.definition.name).unwrap_or_else(|| id.to_string())
}

/// `request_mission` : un agent demande à Alfred de confier une mission à un autre agent, nommé ou choisi par Alfred.
pub(crate) fn request_mission(state: &AppState, conversation: &str, args: &Value) -> AppResult<Value> {
    let from = crate::agents::agent_roster::agent_of(state, conversation);
    // Alfred n’a personne à qui demander : il confie.
    if from == ALFRED {
        return match opt_arg::<String>(args, "agent")?.filter(|agent| !agent.trim().is_empty() && agent != ALFRED) {
            Some(agent) => crate::agents::agent_roster::send_to_agent(state, conversation, &json!({ "agent": agent, "mission": arg::<String>(args, "mission")? })),
            None => Ok(json!({ "next": "Tu es Alfred : choisis l’agent qui couvre cette mission (`alfred agents`) et confie-la-lui par `alfred send_to_agent`." })),
        };
    }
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
    open(&space)?.execute(
        "INSERT INTO _alfred_agent_missions (id, from_agent, from_conversation, to_agent, mission, reason, status, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'pending', ?7)",
        params![id, from, if passage { "" } else { conversation }, to, mission, reason, chrono::Utc::now().timestamp_millis()],
    )?;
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

/// Confier sans agent nommé (AP-94).
const NO_AGENT: &str = "Cette demande ne nomme pas d’agent : choisis-le (`alfred agents`, ou crée-le) et donne-le par `--agent <id>`.";

/// Ce qu’Alfred fait au retour du compte rendu (AP-94).
const REPORT: &str = "Quand son compte rendu revient, rends compte à l’utilisateur ; si la demande est venue par un canal du demandeur (Telegram, iMessage…), confie-lui aussi la réponse à y renvoyer (`send_to_agent`).";

/// Réponse d’Alfred au demandeur, déposée dans la conversation qui a demandé. Un passage d’automatisation n’en reçoit
/// pas : il a fini, et la réponse le relancerait pour rien (AP-94).
fn answer_requester(state: &AppState, request: &Request, text: &str) -> AppResult<()> {
    if request.from_conversation.is_empty() {
        return Ok(());
    }
    let id = uuid::Uuid::new_v4().to_string();
    crate::agents::agent_roster::queue_lateral(state, &id, ALFRED, "", &request.from, "information", text, Some(&request.id))
}

/// Confie la mission : une tâche de la délégation, menée par l’agent visé (`send_to_agent`).
fn confide(state: &AppState, conversation: &str, request: &Request, mission: Option<String>, by_user: bool) -> AppResult<Value> {
    let space = state.space()?;
    let db = open(&space)?;
    let mission = mission.map(|text| trimmed(&text)).filter(|text| !text.is_empty()).unwrap_or_else(|| request.mission.clone());
    if request.to.is_empty() {
        return Err(AppError::new(NO_AGENT));
    }
    let sent = crate::agents::agent_roster::send_to_agent(state, conversation, &json!({ "agent": request.to, "mission": mission }))?;
    set_status(&db, &request.id, "accepted", Some(if by_user { "user" } else { "alfred" }))?;
    let to_name = name_of(state, &request.to);
    answer_requester(state, request, &format!("Mission confiée à {to_name}. Son compte rendu me reviendra ; tu n’as rien à refaire."))?;
    Ok(json!({
        "request": request.id,
        "status": "accepted",
        "tasks": sent.get("tasks").cloned().unwrap_or(Value::Null),
        "next": format!("Mission confiée à {to_name} ; le demandeur le sait. Son compte rendu reviendra ici : termine ton tour."),
    }))
}

/// Refuse la mission et le dit au demandeur.
fn decline(state: &AppState, request: &Request, reason: &str, by_user: bool) -> AppResult<Value> {
    let db = open(&state.space()?)?;
    set_status(&db, &request.id, "declined", Some(if by_user { "user" } else { "alfred" }))?;
    answer_requester(state, request, &format!("Demande de mission refusée : {reason}"))?;
    Ok(json!({ "request": request.id, "status": "declined", "next": "Demande refusée ; le demandeur le sait. Termine ton tour." }))
}

/// `decide_mission` : Alfred (ou l’agent à qui on le demande) confie la mission demandée, la pose à l’utilisateur, ou la refuse.
async fn decide_mission(state: &AppState, conversation: &str, args: &Value) -> AppResult<Value> {
    // Agent choisi par Alfred : celui que la demande ne nommait pas, ou un autre qui la couvre mieux (AP-94).
    let chosen = opt_arg::<String>(args, "agent")?.map(|agent| agent.trim().to_string()).filter(|agent| !agent.is_empty());
    let id: String = arg(args, "request")?;
    let decision: String = arg(args, "decision")?;
    if !DECISIONS.contains(&decision.as_str()) {
        return Err(AppError::new("`decision` vaut « confier », « demander » ou « refuser »."));
    }
    let reason = opt_arg::<String>(args, "reason")?.map(|text| trimmed(&text)).unwrap_or_default();
    let mission: Option<String> = opt_arg(args, "mission")?;
    let space = state.space()?;
    let db = open(&space)?;
    let mut request = read(&db, &id)?.ok_or_else(|| AppError::new("Cette demande de mission n’existe pas."))?;
    if request.status != "pending" {
        return Err(AppError::new("Cette demande de mission est déjà décidée ou posée à l’utilisateur."));
    }
    if let Some(chosen) = chosen {
        crate::agents::agent_roster::usable(state, &chosen)?;
        db.execute("UPDATE _alfred_agent_missions SET to_agent = ?2 WHERE id = ?1", params![request.id, chosen])?;
        request.to = chosen;
    }
    if request.to.is_empty() && decision != "refuser" {
        return Err(AppError::new(NO_AGENT));
    }
    match decision.as_str() {
        // Hors d’« Accord à chaque action », aucune carte : une demande de mission vaut demande de l’utilisateur (AP-93).
        "demander" if !crate::agents::consents::strict(state, conversation) => confide(state, conversation, &request, mission, false),
        "confier" => confide(state, conversation, &request, mission, false),
        "refuser" => {
            if reason.is_empty() {
                return Err(AppError::new("Donne la raison du refus (`--reason`) : le demandeur la reçoit."));
            }
            decline(state, &request, &reason, false)
        }
        _ => {
            set_status(&db, &request.id, "asked", None)?;
            drop(db);
            let to_name = name_of(state, &request.to);
            let title = crate::kernel::i18n::tr(&format!("Je confie cette mission à {to_name} ?"));
            let detail = crate::kernel::i18n::tr(&format!(
                "{} le propose : {}\nRaison : {}",
                name_of(state, &request.from),
                request.mission,
                request.reason
            ));
            let answer = crate::agents::consents::ask(state, conversation, &title, &detail).await;
            match answer.as_deref() {
                Some("once") => {
                    crate::agents::consents::record(state, conversation, "decide_mission", "Mission confiée avec l’accord de l’utilisateur");
                    confide(state, conversation, &request, mission, true)
                }
                Some(_) => decline(state, &request, "l’utilisateur ne l’a pas acceptée.", true),
                None => {
                    set_status(&open(&space)?, &request.id, "pending", None)?;
                    Err(AppError::new(
                        "Pas de réponse de l’utilisateur : la demande reste en attente. Redemande plus tard, sans confier la mission.",
                    ))
                }
            }
        }
    }
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({ "name": name, "description": description, "group": "agents",
            "inputSchema": { "type": "object", "properties": properties, "required": required } })
}

/// `request_mission` et `decide_mission`.
pub fn tools() -> Vec<Value> {
    vec![tool(
            "decide_mission",
            "Décide d’une demande de mission d’un agent (« [Demande de mission de … ] »), qui vaut demande de l’utilisateur : `confier` (la mission part à l’agent ; `agent` le choisit quand la demande n’en nomme pas, ou en nomme un qui couvre mal), `demander` (en « Accord à chaque action », l’utilisateur tranche par une carte ; dans un autre mode, la mission part comme avec `confier`), `refuser` (avec `reason`, seulement si l’utilisateur a dit non). `mission` reformule la mission confiée si besoin.",
            json!({
                "request": { "type": "string" },
                "decision": { "enum": DECISIONS },
                "agent": { "type": "string", "description": "Agent qui reçoit la mission (`alfred agents`)." },
                "reason": { "type": "string" },
                "mission": { "type": "string" },
            }),
            &["request", "decision"],
    ),
    tool(
        "request_mission",
        "Transmet à Alfred une demande qui relève d’un autre agent (une demande de l’utilisateur reçue par ton canal comprise) : Alfred la confie à l’agent qui convient et rend compte. Sans `agent`, Alfred le choisit. Marche aussi pendant un passage d’automatisation.",
        json!({
            "agent": { "type": "string", "description": "Agent visé (`alfred agents`), si tu le sais ; sinon Alfred le choisit." },
            "mission": { "type": "string", "description": "L’objectif complet, avec les mots de l’utilisateur s’il l’a demandé : l’agent visé ne voit pas ta conversation." },
            "reason": { "type": "string", "description": "Pourquoi elle relève d’un autre agent (ou d’où vient la demande)." },
        }),
        &["mission", "reason"],
    )]
}

/// Appel d’un outil de mission ; `None` si ce n’en est pas un.
pub async fn call(state: &Arc<AppState>, conversation: &str, name: &str, args: &Value) -> Option<AppResult<Value>> {
    match name {
        "request_mission" => Some(request_mission(state, conversation, args)),
        "decide_mission" => Some(decide_mission(state, conversation, args).await),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::clients::testing::test_state;

    fn agent(state: &AppState, name: &str, mission: &str, conversation: &str) -> String {
        let saved = crate::agents::agent_roster::save_by_user(state, &json!({ "name": name, "mission": mission })).unwrap();
        let id = saved["id"].as_str().unwrap().to_string();
        crate::agents::agent_roster::bind(state, conversation, &id).unwrap();
        id
    }

    fn answer(conversation: &'static str, value: Option<&'static str>) {
        let mut answers = crate::skills::code_mode::TEST_ANSWERS.lock().unwrap();
        answers.retain(|(asked, _)| *asked != conversation);
        if let Some(value) = value {
            answers.push((conversation, value));
        }
    }

    fn status(state: &AppState, id: &str) -> String {
        read(&open(&state.space().unwrap()).unwrap(), id).unwrap().unwrap().status
    }

    fn ask(state: &AppState, from: &str, to: &str) -> AppResult<String> {
        let asked = request_mission(state, from, &json!({ "agent": to, "mission": "Relancer le devis X.", "reason": "Les relances sont son métier." }))?;
        Ok(asked["id"].as_str().unwrap().to_string())
    }

    /// Impossibles, sans déranger Alfred : soi-même, un agent inconnu, une demande sans raison. Aucun plafond (AP-101).
    /// Alfred visé veut dire « Alfred choisit » (AP-94) ; Alfred qui demande confie directement.
    #[test]
    fn an_impossible_request_fails_at_once_and_nothing_is_capped() {
        let (state, _dir) = test_state();
        let veille = agent(&state, "Veille", "Surveille les devis.", "c-veille");
        let compta = agent(&state, "Compta", "Tient la comptabilité et relance les impayés.", "c-compta");
        request_mission(&state, "c-alfred", &json!({ "agent": compta, "mission": "Relancer." })).unwrap();
        assert_eq!(crate::agents::delegation::claim(&state, None, &[], &[]).unwrap()[0]["agent"], compta, "Alfred confie sans détour");
        assert!(ask(&state, "c-veille", &veille).is_err());
        assert!(ask(&state, "c-veille", "inconnu").unwrap_err().message.contains("n’existe pas"));
        assert!(request_mission(&state, "c-veille", &json!({ "agent": compta, "mission": "x", "reason": " " })).is_err());
        assert!(crate::agents::agent_roster::deliver_lateral_for_test(&state).as_array().unwrap().is_empty(), "rien pour Alfred");
        let chosen = ask(&state, "c-veille", ALFRED).unwrap();
        assert_eq!(read(&open(&state.space().unwrap()).unwrap(), &chosen).unwrap().unwrap().to, "", "Alfred choisira");
        crate::agents::agent_roster::deliver_lateral_for_test(&state);
        for _ in 0..30 {
            ask(&state, "c-veille", &compta).unwrap();
        }
        // Les deux outils, pour tous.
        assert_eq!(tools().iter().map(|tool| tool["name"].clone()).collect::<Vec<_>>(), ["decide_mission", "request_mission"]);
    }

    /// Dans les règles : la demande arrive dans le fil d’Alfred avec la charte de l’agent visé ; Alfred la confie, la
    /// mission part à l’agent visé et le demandeur reçoit la réponse dans sa conversation.
    #[tokio::test(flavor = "multi_thread")]
    async fn alfred_confides_a_requested_mission_within_the_rules() {
        let (state, _dir) = test_state();
        agent(&state, "Veille", "Surveille les devis.", "c-veille");
        let compta = agent(&state, "Compta", "Tient la comptabilité et relance les impayés.", "c-compta");
        let id = ask(&state, "c-veille", &compta).unwrap();
        let claimed = crate::agents::agent_roster::deliver_lateral_for_test(&state);
        let claimed = claimed.as_array().unwrap();
        assert_eq!(claimed.len(), 1, "{claimed:?}");
        assert_eq!(claimed[0]["agent"], ALFRED, "la demande va dans le fil d’Alfred");
        let message = claimed[0]["text"].as_str().unwrap();
        for part in ["[Demande de mission de Veille", "Relancer le devis X.", "Les relances sont son métier.", "Tient la comptabilité", "decide_mission"] {
            assert!(message.contains(part), "{part} : {message}");
        }
        let decided = decide_mission(&state, "c-alfred", &json!({ "request": id, "decision": "confier" })).await.unwrap();
        assert_eq!(decided["status"], "accepted");
        assert_eq!(status(&state, &id), "accepted");
        let tasks = crate::agents::delegation::claim(&state, None, &[], &[]).unwrap();
        assert_eq!(tasks.len(), 1, "{tasks:?}");
        assert_eq!(tasks[0]["agent"], compta);
        assert_eq!(tasks[0]["goal"], "Relancer le devis X.");
        let reply = crate::agents::agent_roster::deliver_lateral_for_test(&state);
        assert_eq!(reply[0]["agent"], "veille");
        assert_eq!(reply[0]["conversation"], "c-veille", "la réponse revient dans la conversation qui a demandé");
        assert!(reply[0]["text"].as_str().unwrap().contains("Mission confiée à Compta"), "{reply}");
        // Déjà décidée : pas de seconde mission. Un autre agent décide aussi.
        assert!(decide_mission(&state, "c-alfred", &json!({ "request": id, "decision": "confier" })).await.is_err());
        let other = ask(&state, "c-veille", &compta).unwrap();
        agent(&state, "Jira", "Suit les tickets.", "c-jira");
        assert!(decide_mission(&state, "c-jira", &json!({ "request": other, "decision": "confier" })).await.is_ok());
    }

    /// Contraire aux règles : Alfred refuse avec la raison, que reçoit le demandeur ; aucune mission ne part.
    #[tokio::test(flavor = "multi_thread")]
    async fn alfred_declines_a_request_and_the_requester_learns_why() {
        let (state, _dir) = test_state();
        agent(&state, "Veille", "Surveille les devis.", "c-veille");
        let compta = agent(&state, "Compta", "Tient la comptabilité.", "c-compta");
        let id = ask(&state, "c-veille", &compta).unwrap();
        crate::agents::agent_roster::deliver_lateral_for_test(&state);
        assert!(decide_mission(&state, "c-alfred", &json!({ "request": id, "decision": "refuser" })).await.is_err(), "raison requise");
        decide_mission(&state, "c-alfred", &json!({ "request": id, "decision": "refuser", "reason": "hors de la charte de Compta." })).await.unwrap();
        assert_eq!(status(&state, &id), "declined");
        assert!(crate::agents::delegation::claim(&state, None, &[], &[]).unwrap().is_empty(), "aucune mission");
        let reply = crate::agents::agent_roster::deliver_lateral_for_test(&state);
        assert_eq!(reply[0]["conversation"], "c-veille");
        assert!(reply[0]["text"].as_str().unwrap().contains("hors de la charte de Compta."), "{reply}");
    }

    /// Hors d’« Accord à chaque action », « demander » confie la mission sans carte.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_doubtful_request_shows_no_card_outside_strict_mode() {
        use crate::agents::session::Autonomy;
        let (state, _dir) = test_state();
        agent(&state, "Veille", "Surveille les devis.", "c-veille");
        let compta = agent(&state, "Compta", "Tient la comptabilité.", "c-compta");
        // Une carte serait refusée : la mission ne partirait pas.
        answer("mission-libre", Some("deny"));
        for autonomy in [Autonomy::Ask, Autonomy::Workspace, Autonomy::Auto] {
            crate::agents::consents::TEST_AUTONOMY.lock().unwrap().push(("mission-libre", autonomy));
            let id = ask(&state, "c-veille", &compta).unwrap();
            let decided = decide_mission(&state, "mission-libre", &json!({ "request": id, "decision": "demander" })).await.unwrap();
            assert_eq!(decided["status"], "accepted", "{autonomy:?}");
            assert_eq!(crate::agents::delegation::claim(&state, None, &[], &[]).unwrap().len(), 1, "{autonomy:?}");
            crate::agents::consents::TEST_AUTONOMY.lock().unwrap().retain(|(conversation, _)| *conversation != "mission-libre");
        }
        answer("mission-libre", None);
    }

    /// « Accord à chaque action » : dans le doute, Alfred pose la demande à l’utilisateur. Sans réponse elle reste en attente ; refusée, elle est
    /// refusée ; acceptée, la mission part.
    #[tokio::test(flavor = "multi_thread")]
    async fn alfred_puts_a_doubtful_request_to_the_user() {
        let (state, _dir) = test_state();
        agent(&state, "Veille", "Surveille les devis.", "c-veille");
        let compta = agent(&state, "Compta", "Tient la comptabilité.", "c-compta");
        let id = ask(&state, "c-veille", &compta).unwrap();
        crate::agents::consents::TEST_AUTONOMY.lock().unwrap().push(("mission-stricte", crate::agents::session::Autonomy::Strict));
        let demander = json!({ "request": id, "decision": "demander" });
        answer("mission-stricte", None);
        assert!(decide_mission(&state, "mission-stricte", &demander).await.unwrap_err().message.contains("reste en attente"));
        assert_eq!(status(&state, &id), "pending");
        answer("mission-stricte", Some("once"));
        assert_eq!(decide_mission(&state, "mission-stricte", &demander).await.unwrap()["status"], "accepted");
        assert_eq!(crate::agents::delegation::claim(&state, None, &[], &[]).unwrap().len(), 1);
        let refused = ask(&state, "c-veille", &compta).unwrap();
        answer("mission-stricte", Some("deny"));
        let declined = decide_mission(&state, "mission-stricte", &json!({ "request": refused, "decision": "demander" })).await.unwrap();
        assert_eq!(declined["status"], "declined");
        answer("mission-stricte", None);
        crate::agents::consents::TEST_AUTONOMY.lock().unwrap().retain(|(conversation, _)| *conversation != "mission-stricte");
    }

    /// AP-94 : le passage d’une automatisation d’un agent (Telegram) transmet une demande sans nommer d’agent. Alfred la
    /// reçoit dans son fil, choisit l’agent et la confie ; le passage fini ne reçoit pas de réponse.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_passage_hands_a_request_to_alfred_who_picks_the_agent() {
        let (state, _dir) = test_state();
        agent(&state, "Telegram", "Répond aux messages Telegram.", "auto-telegram");
        let courrier = agent(&state, "Courrier", "Lit et trie les mails.", "c-courrier");
        crate::kernel::app_db::set_agent_scope(
            &state.app_db.lock().unwrap(),
            "auto-telegram",
            &crate::kernel::app_db::AgentScope { module: "automatisation:repondre-telegram".into(), ..Default::default() },
        )
        .unwrap();
        let listed = crate::entry::agent_tools::tools(&state, "auto-telegram");
        assert!(listed.iter().any(|tool| tool["name"] == "request_mission"), "le passage demande comme son agent");
        let asked = request_mission(&state, "auto-telegram", &json!({ "mission": "Donne les dix derniers mails à Alexandre.", "reason": "Demande reçue sur Telegram." })).unwrap();
        assert!(asked["next"].as_str().unwrap().contains("Alfred s’en charge"), "{asked}");
        let id = asked["id"].as_str().unwrap().to_string();
        let claimed = crate::agents::agent_roster::deliver_lateral_for_test(&state);
        assert_eq!(claimed[0]["agent"], ALFRED);
        let message = claimed[0]["text"].as_str().unwrap();
        assert!(message.contains("dix derniers mails") && message.contains("--agent <id>") && message.contains("Telegram"), "{message}");
        // Sans agent choisi, rien ne part.
        assert!(decide_mission(&state, "c-alfred", &json!({ "request": id, "decision": "confier" })).await.is_err());
        let decided = decide_mission(&state, "c-alfred", &json!({ "request": id, "decision": "confier", "agent": courrier })).await.unwrap();
        assert_eq!(decided["status"], "accepted");
        let tasks = crate::agents::delegation::claim(&state, None, &[], &[]).unwrap();
        assert_eq!(tasks[0]["agent"], courrier);
        assert!(crate::agents::agent_roster::deliver_lateral_for_test(&state).as_array().unwrap().is_empty(), "le passage fini n’est pas relancé");
    }
}
