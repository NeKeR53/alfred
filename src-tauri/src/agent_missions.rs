//! Demande de mission (AP-16, `docs/agents-et-pastille.md`) : un agent qui voit qu’un travail relève d’un autre agent
//! ne peut pas le lui ordonner (AP-8 : entre agents, des questions et des informations). Il le demande à Alfred,
//! avec l’agent visé, la mission et la raison (`request_mission`).
//!
//! - La demande va dans le fil d’Alfred comme un message : Alfred y décide seul, avec la charte de l’agent visé sous
//!   les yeux. Dans les règles (la mission entre dans la charte de l’agent visé et ne demande aucune action chez un
//!   service qu’il ne peut pas faire sans accord), il la confie (`decide_mission --decision confier` : la mission part
//!   par `send_to_agent`). Hors des règles ou dans le doute, il la pose à l’utilisateur (`--decision demander` : une
//!   carte d’accord dans son fil, doublée dans la pastille, que le cœur applique). Contraire aux règles, il la refuse
//!   (`--decision refuser`, avec la raison).
//! - Le demandeur apprend la décision par une réponse dans sa conversation.
//! - Refusées d’office, sans déranger Alfred : un agent inconnu, à valider, Alfred lui-même, soi-même, et au-delà du
//!   plafond des échanges de la paire (20 messages en 10 minutes, demandes comprises).
//! - Chaque demande laisse une trace dans le fil d’Alfred (`agent_traces.rs`).

use std::sync::Arc;

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use crate::agent_roster::{Outside, ALFRED, LATERAL_LIMIT};
use crate::error::{arg, opt_arg, AppError, AppResult};
use crate::space::Space;
use crate::state::AppState;

const MAX_MISSION: usize = 4_000;
const MAX_REASON: usize = 1_000;
const DECISIONS: [&str; 3] = ["confier", "demander", "refuser"];

fn open(space: &Space) -> AppResult<Connection> {
    let db = crate::space_db::open(space)?;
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
    to: String,
    mission: String,
    reason: String,
    /// `pending`, `asked` (posée à l’utilisateur), `accepted`, `declined`.
    status: String,
}

fn read(db: &Connection, id: &str) -> AppResult<Option<Request>> {
    Ok(db
        .query_row(
            "SELECT id, from_agent, to_agent, mission, reason, status FROM _alfred_agent_missions WHERE id = ?1",
            [id],
            |row| {
                Ok(Request {
                    id: row.get(0)?,
                    from: row.get(1)?,
                    to: row.get(2)?,
                    mission: row.get(3)?,
                    reason: row.get(4)?,
                    status: row.get(5)?,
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
    crate::agent_roster::find(state, id).ok().flatten().map(|agent| agent.definition.name).unwrap_or_else(|| id.to_string())
}

/// `request_mission` : un agent demande à Alfred de confier une mission à un autre agent.
fn request_mission(state: &AppState, conversation: &str, args: &Value) -> AppResult<Value> {
    let from = crate::agent_roster::agent_of(state, conversation);
    if from == ALFRED {
        return Err(AppError::new("Alfred confie lui-même ses missions : `send_to_agent`."));
    }
    let to: String = arg(args, "agent")?;
    if to == from {
        return Err(AppError::new("Un agent ne se demande pas de mission à lui-même : fais ce travail."));
    }
    if to == ALFRED {
        return Err(AppError::new("Alfred ne se confie pas de mission : pose-lui ta question dans ton compte rendu."));
    }
    let target = crate::agent_roster::usable(state, &to)?;
    let mission = trimmed(&arg::<String>(args, "mission")?);
    if mission.is_empty() || mission.chars().count() > MAX_MISSION {
        return Err(AppError::new("La mission demandée compte de 1 à 4 000 caractères."));
    }
    let reason = trimmed(&arg::<String>(args, "reason")?);
    if reason.is_empty() || reason.chars().count() > MAX_REASON {
        return Err(AppError::new("La raison d’une demande de mission compte de 1 à 1 000 caractères."));
    }
    let space = state.space()?;
    if crate::agent_roster::lateral_capped(&space, &from, &to)? {
        return Err(AppError::new(format!(
            "Plafond atteint : {LATERAL_LIMIT} messages entre ces deux agents en 10 minutes, demandes de mission comprises. Termine ton tour sans relancer."
        )));
    }
    let id = uuid::Uuid::new_v4().to_string();
    open(&space)?.execute(
        "INSERT INTO _alfred_agent_missions (id, from_agent, from_conversation, to_agent, mission, reason, status, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'pending', ?7)",
        params![id, from, conversation, to, mission, reason, chrono::Utc::now().timestamp_millis()],
    )?;
    // Dans la file des échanges (plafond de la paire), déposée dans le fil d’Alfred.
    crate::agent_roster::queue_lateral(state, &id, &from, conversation, &to, "mission", &mission, None)?;
    crate::agent_traces::record(
        state,
        crate::agent_traces::Kind::MissionRequest,
        &from,
        ALFRED,
        &format!("Pour {} : {mission}\nRaison : {reason}", target.definition.name),
    );
    let summary = crate::i18n::fr(format!("{from} → {ALFRED} : demande de mission pour {to}"));
    crate::functions::journal(state, "agent", &format!("agent:{from}"), true, None, &summary, None);
    Ok(json!({
        "id": id,
        "next": format!(
            "Demande transmise à Alfred : il confiera la mission à {} ou la soumettra à l’utilisateur. Sa décision arrivera plus tard, comme un message : termine ton tour, sans faire ce travail toi-même.",
            target.definition.name
        ),
    }))
}

/// Message déposé dans le fil d’Alfred pour la demande `id` : la demande, la charte de l’agent visé, et la règle.
pub fn message_for_alfred(state: &AppState, id: &str) -> Option<String> {
    let space = state.space().ok()?;
    let request = read(&open(&space).ok()?, id).ok()??;
    let target = crate::agent_roster::find(state, &request.to).ok().flatten()?;
    let definition = &target.definition;
    let outside = match definition.outside() {
        Outside::Free => "il agit chez un service sans demander",
        Outside::Drafts => "il crée des brouillons chez un service sans demander ; tout envoi ou autre changement y attend l’accord de l’utilisateur",
        Outside::Asks => "tout envoi ou changement chez un service attend l’accord de l’utilisateur",
    };
    Some(format!(
        "[Demande de mission de {from_name} ({from}), identifiant {id}]\nPour {to_name} ({to}) : {mission}\nRaison : {reason}\n\nCharte de {to_name} : « {charter} » ; {outside}.\n\nDécide seul. Dans les règles (la mission entre dans la charte de {to_name} et ne demande aucune action chez un service qu’il n’a pas le droit de faire sans accord) : `alfred decide_mission --request {id} --decision confier`. Hors des règles ou dans le doute : `alfred decide_mission --request {id} --decision demander` (l’utilisateur tranche dans la pastille). Contraire aux règles : `alfred decide_mission --request {id} --decision refuser --reason \"…\"`. Ne fais pas la mission toi-même.",
        from_name = name_of(state, &request.from),
        from = request.from,
        to_name = definition.name,
        to = request.to,
        mission = request.mission,
        reason = request.reason,
        charter = definition.mission,
    ))
}

/// Réponse d’Alfred au demandeur, déposée dans la conversation qui a demandé.
fn answer_requester(state: &AppState, request: &Request, text: &str) -> AppResult<()> {
    let id = uuid::Uuid::new_v4().to_string();
    crate::agent_roster::queue_lateral(state, &id, ALFRED, "", &request.from, "information", text, Some(&request.id))
}

/// Confie la mission : une tâche de la délégation, menée par l’agent visé (`send_to_agent`).
fn confide(state: &AppState, conversation: &str, request: &Request, mission: Option<String>, by_user: bool) -> AppResult<Value> {
    let space = state.space()?;
    let db = open(&space)?;
    let mission = mission.map(|text| trimmed(&text)).filter(|text| !text.is_empty()).unwrap_or_else(|| request.mission.clone());
    let sent = crate::agent_roster::send_to_agent(state, conversation, &json!({ "agent": request.to, "mission": mission }))?;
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

/// `decide_mission` : Alfred confie la mission demandée, la pose à l’utilisateur, ou la refuse.
async fn decide_mission(state: &AppState, conversation: &str, args: &Value) -> AppResult<Value> {
    if crate::agent_roster::agent_of(state, conversation) != ALFRED || crate::agents::delegation::runs_for_another(state, conversation) {
        return Err(AppError::new("Seul Alfred décide des demandes de mission."));
    }
    let id: String = arg(args, "request")?;
    let decision: String = arg(args, "decision")?;
    if !DECISIONS.contains(&decision.as_str()) {
        return Err(AppError::new("`decision` vaut « confier », « demander » ou « refuser »."));
    }
    let reason = opt_arg::<String>(args, "reason")?.map(|text| trimmed(&text)).unwrap_or_default();
    let mission: Option<String> = opt_arg(args, "mission")?;
    let space = state.space()?;
    let db = open(&space)?;
    let request = read(&db, &id)?.ok_or_else(|| AppError::new("Cette demande de mission n’existe pas."))?;
    if request.status != "pending" {
        return Err(AppError::new("Cette demande de mission est déjà décidée ou posée à l’utilisateur."));
    }
    match decision.as_str() {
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
            let title = crate::i18n::tr(&format!("Je confie cette mission à {to_name} ?"));
            let detail = crate::i18n::tr(&format!(
                "{} le propose : {}\nRaison : {}",
                name_of(state, &request.from),
                request.mission,
                request.reason
            ));
            let answer = crate::consents::ask(state, conversation, &title, &detail).await;
            match answer.as_deref() {
                Some("once") => {
                    crate::consents::record(state, conversation, "decide_mission", "Mission confiée avec l’accord de l’utilisateur");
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

/// `request_mission` pour un agent (pas Alfred, pas un délégué) ; `decide_mission` pour Alfred (pas un délégué).
pub fn tools(state: &AppState, conversation: &str) -> Vec<Value> {
    if crate::agents::delegation::runs_for_another(state, conversation) {
        return Vec::new();
    }
    if crate::agent_roster::agent_of(state, conversation) == ALFRED {
        return vec![tool(
            "decide_mission",
            "Décide d’une demande de mission d’un agent (« [Demande de mission de … ] ») : `confier` (dans les règles : la mission part à l’agent visé), `demander` (hors des règles ou dans le doute : l’utilisateur tranche dans la pastille), `refuser` (avec `reason`). `mission` reformule la mission confiée si besoin.",
            json!({
                "request": { "type": "string" },
                "decision": { "enum": DECISIONS },
                "reason": { "type": "string" },
                "mission": { "type": "string" },
            }),
            &["request", "decision"],
        )];
    }
    vec![tool(
        "request_mission",
        "Demande à Alfred de confier une mission à un autre agent, quand un travail relève de lui : tu ne peux pas le lui ordonner. Alfred la confie ou la soumet à l’utilisateur ; sa décision arrive plus tard, comme un message.",
        json!({
            "agent": { "type": "string", "description": "Agent visé (`alfred agents`)." },
            "mission": { "type": "string", "description": "L’objectif complet : l’agent visé ne voit pas ta conversation." },
            "reason": { "type": "string", "description": "Pourquoi cette mission relève de lui." },
        }),
        &["agent", "mission", "reason"],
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
    use crate::clients::testing::test_state;

    fn agent(state: &AppState, name: &str, mission: &str, conversation: &str) -> String {
        let saved = crate::agent_roster::save_by_user(state, &json!({ "name": name, "mission": mission })).unwrap();
        let id = saved["id"].as_str().unwrap().to_string();
        crate::agent_roster::bind(state, conversation, &id).unwrap();
        id
    }

    fn answer(conversation: &'static str, value: Option<&'static str>) {
        let mut answers = crate::code_mode::TEST_ANSWERS.lock().unwrap();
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

    /// Refusées d’office, sans déranger Alfred : Alfred qui demande, Alfred visé, soi-même, un agent inconnu ou à
    /// valider, une demande sans raison, et au-delà du plafond de la paire.
    #[test]
    fn a_request_outside_the_rules_is_refused_at_once() {
        let (state, _dir) = test_state();
        let veille = agent(&state, "Veille", "Surveille les devis.", "c-veille");
        let compta = agent(&state, "Compta", "Tient la comptabilité et relance les impayés.", "c-compta");
        let proposed = crate::agent_roster::propose(&state, "c-alfred", &json!({ "name": "Brouillon", "mission": "Pas validé." })).unwrap();
        assert!(ask(&state, "c-alfred", &compta).unwrap_err().message.contains("Alfred confie lui-même"));
        assert!(ask(&state, "c-veille", ALFRED).is_err());
        assert!(ask(&state, "c-veille", &veille).is_err());
        assert!(ask(&state, "c-veille", "inconnu").unwrap_err().message.contains("n’existe pas"));
        assert!(ask(&state, "c-veille", proposed["id"].as_str().unwrap()).unwrap_err().message.contains("attend l’accord"));
        assert!(request_mission(&state, "c-veille", &json!({ "agent": compta, "mission": "x", "reason": " " })).is_err());
        assert!(crate::agent_roster::claim_lateral(&state).unwrap().as_array().unwrap().is_empty(), "rien pour Alfred");
        // Plafond de la paire : les questions et les demandes comptent ensemble.
        for _ in 0..LATERAL_LIMIT {
            ask(&state, "c-veille", &compta).unwrap();
        }
        assert!(ask(&state, "c-veille", &compta).unwrap_err().message.contains("Plafond atteint"));
        // Les outils : `request_mission` pour un agent, `decide_mission` pour Alfred.
        assert_eq!(tools(&state, "c-veille")[0]["name"], "request_mission");
        assert_eq!(tools(&state, "c-alfred")[0]["name"], "decide_mission");
    }

    /// La charte transmise à Alfred dit ce que l’agent visé fait chez un service sans accord (AP-31).
    #[test]
    fn alfred_reads_what_the_agent_may_do_outside() {
        let (state, _dir) = test_state();
        agent(&state, "Veille", "Surveille les devis.", "c-veille");
        for (id, free, expected) in [
            ("rien", json!([]), "tout envoi ou changement chez un service attend l’accord"),
            ("mails", json!(["brouillon"]), "il crée des brouillons chez un service sans demander ; tout envoi"),
            ("libre", json!(["exterieur"]), "il agit chez un service sans demander"),
        ] {
            crate::agent_roster::save_by_user(&state, &json!({ "id": id, "name": id, "mission": "Répond.", "withoutAsking": free })).unwrap();
            let request = ask(&state, "c-veille", id).unwrap();
            let message = message_for_alfred(&state, &request).unwrap();
            assert!(message.contains(expected), "{message}");
        }
    }

    /// Dans les règles : la demande arrive dans le fil d’Alfred avec la charte de l’agent visé ; Alfred la confie, la
    /// mission part à l’agent visé et le demandeur reçoit la réponse dans sa conversation.
    #[tokio::test(flavor = "multi_thread")]
    async fn alfred_confides_a_requested_mission_within_the_rules() {
        let (state, _dir) = test_state();
        agent(&state, "Veille", "Surveille les devis.", "c-veille");
        let compta = agent(&state, "Compta", "Tient la comptabilité et relance les impayés.", "c-compta");
        let id = ask(&state, "c-veille", &compta).unwrap();
        let claimed = crate::agent_roster::claim_lateral(&state).unwrap();
        let claimed = claimed.as_array().unwrap();
        assert_eq!(claimed.len(), 1, "{claimed:?}");
        assert_eq!(claimed[0]["agent"], ALFRED, "la demande va dans le fil d’Alfred");
        let message = claimed[0]["text"].as_str().unwrap();
        for part in ["[Demande de mission de Veille", "Relancer le devis X.", "Les relances sont son métier.", "Tient la comptabilité", "attend l’accord de l’utilisateur", "decide_mission"] {
            assert!(message.contains(part), "{part} : {message}");
        }
        let decided = decide_mission(&state, "c-alfred", &json!({ "request": id, "decision": "confier" })).await.unwrap();
        assert_eq!(decided["status"], "accepted");
        assert_eq!(status(&state, &id), "accepted");
        let tasks = crate::agents::delegation::claim(&state, None, &[], &[]).unwrap();
        assert_eq!(tasks.len(), 1, "{tasks:?}");
        assert_eq!(tasks[0]["agent"], compta);
        assert_eq!(tasks[0]["goal"], "Relancer le devis X.");
        let reply = crate::agent_roster::claim_lateral(&state).unwrap();
        assert_eq!(reply[0]["agent"], "veille");
        assert_eq!(reply[0]["conversation"], "c-veille", "la réponse revient dans la conversation qui a demandé");
        assert!(reply[0]["text"].as_str().unwrap().contains("Mission confiée à Compta"), "{reply}");
        // Déjà décidée : pas de seconde mission ; seul Alfred décide.
        assert!(decide_mission(&state, "c-alfred", &json!({ "request": id, "decision": "confier" })).await.is_err());
        let other = ask(&state, "c-veille", &compta).unwrap();
        assert!(decide_mission(&state, "c-compta", &json!({ "request": other, "decision": "confier" })).await.is_err());
    }

    /// Contraire aux règles : Alfred refuse avec la raison, que reçoit le demandeur ; aucune mission ne part.
    #[tokio::test(flavor = "multi_thread")]
    async fn alfred_declines_a_request_and_the_requester_learns_why() {
        let (state, _dir) = test_state();
        agent(&state, "Veille", "Surveille les devis.", "c-veille");
        let compta = agent(&state, "Compta", "Tient la comptabilité.", "c-compta");
        let id = ask(&state, "c-veille", &compta).unwrap();
        crate::agent_roster::claim_lateral(&state).unwrap();
        assert!(decide_mission(&state, "c-alfred", &json!({ "request": id, "decision": "refuser" })).await.is_err(), "raison requise");
        decide_mission(&state, "c-alfred", &json!({ "request": id, "decision": "refuser", "reason": "hors de la charte de Compta." })).await.unwrap();
        assert_eq!(status(&state, &id), "declined");
        assert!(crate::agents::delegation::claim(&state, None, &[], &[]).unwrap().is_empty(), "aucune mission");
        let reply = crate::agent_roster::claim_lateral(&state).unwrap();
        assert_eq!(reply[0]["conversation"], "c-veille");
        assert!(reply[0]["text"].as_str().unwrap().contains("hors de la charte de Compta."), "{reply}");
    }

    /// Dans le doute, Alfred pose la demande à l’utilisateur : sans réponse elle reste en attente ; refusée, elle est
    /// refusée ; acceptée, la mission part.
    #[tokio::test(flavor = "multi_thread")]
    async fn alfred_puts_a_doubtful_request_to_the_user() {
        let (state, _dir) = test_state();
        agent(&state, "Veille", "Surveille les devis.", "c-veille");
        let compta = agent(&state, "Compta", "Tient la comptabilité.", "c-compta");
        let id = ask(&state, "c-veille", &compta).unwrap();
        let demander = json!({ "request": id, "decision": "demander" });
        answer("c-alfred", None);
        assert!(decide_mission(&state, "c-alfred", &demander).await.unwrap_err().message.contains("reste en attente"));
        assert_eq!(status(&state, &id), "pending");
        answer("c-alfred", Some("once"));
        assert_eq!(decide_mission(&state, "c-alfred", &demander).await.unwrap()["status"], "accepted");
        assert_eq!(crate::agents::delegation::claim(&state, None, &[], &[]).unwrap().len(), 1);
        let refused = ask(&state, "c-veille", &compta).unwrap();
        answer("c-alfred", Some("deny"));
        let declined = decide_mission(&state, "c-alfred", &json!({ "request": refused, "decision": "demander" })).await.unwrap();
        assert_eq!(declined["status"], "declined");
        answer("c-alfred", None);
    }
}
