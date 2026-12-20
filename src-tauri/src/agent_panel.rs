//! Panneau de droite d’un agent (AP-17, `docs/agents-et-pastille.md`) : ce que la page d’un agent montre de lui, lu en
//! une seule commande (`roster.panel`) pour les parties qui viennent du cœur.
//!
//! - **Missions et échanges** : missions reçues d’Alfred (tâches de la délégation, `send_to_agent`), demandes de
//!   mission (`_alfred_agent_missions`, AP-16) et questions, informations, réponses avec les autres agents (traces).
//!   Pour Alfred : les missions qu’il a confiées, à qui, et les demandes qu’il a reçues.
//! - **Mémoire** : son carnet (`.alfred/agents/<id>/carnet/`), nombre de notes et dernière note.
//! - **Activité** sur 7 jours : temps de travail, tours, erreurs, d’après les tours enregistrés de ses conversations ;
//!   les jetons seulement si chaque tour de la période porte ceux rapportés par son harnais (`usage`), jamais une
//!   estimation ni une somme partielle.
//!
//! - **Activités en cours** (AP-10) : la vue de `pill.activities.state`, rendue ici pour ne pas ajouter une lecture
//!   au premier affichage ; le panneau suit ensuite l’événement `pill:activities`.
//!
//! Chaque partie se lit à part : une panne ne fait tomber qu’elle (`{ "error": … }`), les autres arrivent. Tout passe
//! hors des fils d’exécution. Les dossiers accordés restent lus à part (`roster.folders.list`) : un partage lent ne
//! doit retenir que leur ligne. `roster.notebook` ouvre le carnet en lecture pour l’utilisateur.

use std::path::Path;
use std::sync::Arc;

use rusqlite::{params, Connection};
use serde_json::{json, Value};

use crate::agent_roster::{ALFRED, BUILDER};
use crate::error::{arg, opt_arg, AppError, AppResult};
use crate::space::Space;
use crate::state::AppState;

/// Période de l’activité.
pub const ACTIVITY_DAYS: i64 = 7;
/// Lignes de missions et d’échanges rendues au plus.
const MAX_EXCHANGES: usize = 8;
/// Texte d’une ligne de mission ou d’échange, coupé.
const LINE_CHARS: usize = 200;
/// Extrait de la dernière note.
const NOTE_CHARS: usize = 200;
/// Une note du carnet lue en entier au plus (le carnet borne déjà chaque note à 200 Ko).
const MAX_NOTE_READ: usize = 200 * 1024;

const COMMANDS: [&str; 2] = ["roster.panel", "roster.notebook"];

fn clip(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        return flat;
    }
    let mut cut: String = flat.chars().take(max.saturating_sub(1)).collect();
    cut = cut.trim_end().to_string();
    cut.push('…');
    cut
}

fn checked_agent(agent: &str) -> AppResult<()> {
    if agent == ALFRED || agent == BUILDER || crate::space::valid_id(agent) {
        Ok(())
    } else {
        Err(AppError::new("Identifiant d’agent invalide."))
    }
}

/// Une partie du panneau : sa valeur, ou sa panne, sans retenir les autres.
fn part(read: impl FnOnce() -> AppResult<Value>) -> Value {
    match read() {
        Ok(value) => value,
        Err(error) => json!({ "error": error.message }),
    }
}

fn has_table(db: &Connection, name: &str) -> AppResult<bool> {
    Ok(db.prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1")?.exists([name])?)
}

// ---------------------------------------------------------------------------------------------------------------
// Missions et échanges
// ---------------------------------------------------------------------------------------------------------------

struct Line {
    id: String,
    kind: &'static str,
    direction: &'static str,
    peer: String,
    text: String,
    status: Option<String>,
    at: i64,
}

fn exchanges(state: &AppState, space: &Space, agent: &str) -> AppResult<Value> {
    let db = crate::space_db::open(space)?;
    let mut lines: Vec<Line> = Vec::new();
    let limit = MAX_EXCHANGES as i64;
    if has_table(&db, "_alfred_agent_tasks")?
        && db.prepare("SELECT 1 FROM pragma_table_info('_alfred_agent_tasks') WHERE name = 'agent'")?.exists([])?
    {
        // Missions confiées par Alfred (`send_to_agent`) : seules les tâches de la délégation qui portent un agent.
        // Alfred : toutes celles qu’il a confiées ; un agent : celles qu’il a reçues.
        let mut statement = db.prepare(
            "SELECT id, agent, goal, status, created_at FROM _alfred_agent_tasks
             WHERE agent IS NOT NULL AND agent <> '' AND (?1 = 'alfred' OR agent = ?1)
             ORDER BY created_at DESC LIMIT ?2",
        )?;
        let rows: Vec<(String, String, String, String, i64)> = statement
            .query_map(params![agent, limit], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)))?
            .collect::<Result<_, _>>()?;
        for (id, target, goal, status, at) in rows {
            let confided = agent == ALFRED;
            lines.push(Line {
                id: format!("task:{id}"),
                kind: if confided { "missionConfided" } else { "missionReceived" },
                direction: if confided { "out" } else { "in" },
                peer: if confided { target } else { ALFRED.into() },
                text: clip(&goal, LINE_CHARS),
                status: Some(status),
                at,
            });
        }
    }
    if has_table(&db, "_alfred_agent_missions")? {
        // Demandes de mission (AP-16) : celles qu’il a faites, celles qui le visent ; Alfred les reçoit toutes.
        let mut statement = db.prepare(
            "SELECT id, from_agent, to_agent, mission, status, created_at FROM _alfred_agent_missions
             WHERE ?1 = 'alfred' OR from_agent = ?1 OR to_agent = ?1 ORDER BY created_at DESC LIMIT ?2",
        )?;
        let rows: Vec<(String, String, String, String, String, i64)> = statement
            .query_map(params![agent, limit], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?))
            })?
            .collect::<Result<_, _>>()?;
        for (id, from, to, mission, status, at) in rows {
            let (kind, direction, peer) = if agent == ALFRED {
                ("missionRequestReceived", "in", from)
            } else if from == agent {
                ("missionRequested", "out", to)
            } else {
                ("missionRequestedFor", "in", from)
            };
            lines.push(Line { id: format!("mission:{id}"), kind, direction, peer, text: clip(&mission, LINE_CHARS), status: Some(status), at });
        }
    }
    if agent != ALFRED && has_table(&db, "_alfred_agent_traces")? {
        // Questions, informations et réponses entre agents ; les traces de mission sont déjà dites plus haut.
        let mut statement = db.prepare(
            "SELECT id, kind, from_agent, to_agent, text, at FROM _alfred_agent_traces
             WHERE kind IN ('question', 'information', 'answer') AND (from_agent = ?1 OR to_agent = ?1)
             ORDER BY at DESC LIMIT ?2",
        )?;
        let rows: Vec<(String, String, String, String, String, i64)> = statement
            .query_map(params![agent, limit], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?))
            })?
            .collect::<Result<_, _>>()?;
        for (id, kind, from, to, text, at) in rows {
            let out = from == agent;
            lines.push(Line {
                id: format!("trace:{id}"),
                kind: match kind.as_str() {
                    "question" => "question",
                    "answer" => "answer",
                    _ => "information",
                },
                direction: if out { "out" } else { "in" },
                peer: if out { to } else { from },
                text: clip(&text, LINE_CHARS),
                status: None,
                at,
            });
        }
    }
    lines.sort_by(|left, right| right.at.cmp(&left.at));
    lines.truncate(MAX_EXCHANGES);
    let names: std::collections::HashMap<String, String> = crate::agent_roster::all(state)?
        .into_iter()
        .map(|agent| (agent.definition.id.clone(), agent.definition.name))
        .collect();
    let items: Vec<Value> = lines
        .into_iter()
        .map(|line| {
            let peer_name = names.get(&line.peer).cloned().unwrap_or_else(|| line.peer.clone());
            json!({
                "id": line.id, "kind": line.kind, "direction": line.direction, "peer": line.peer, "peerName": peer_name,
                "text": line.text, "status": line.status, "at": line.at,
            })
        })
        .collect();
    Ok(json!({ "items": items }))
}

// ---------------------------------------------------------------------------------------------------------------
// Carnet
// ---------------------------------------------------------------------------------------------------------------

/// Notes du carnet (fichiers `.md`), avec leur date de modification (ms), la plus récente d’abord.
fn notes(dir: &Path) -> Vec<(String, i64)> {
    let mut found: Vec<(String, i64)> = crate::agent_roster::notes_of(dir)
        .iter()
        .filter_map(|note| note["path"].as_str().map(str::to_string))
        .map(|path| {
            let modified = std::fs::metadata(dir.join(&path))
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|elapsed| elapsed.as_millis() as i64)
                .unwrap_or(0);
            (path, modified)
        })
        .collect();
    found.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
    found
}

fn notebook(space: &Space, agent: &str) -> AppResult<Value> {
    let dir = crate::agent_roster::notebook_dir(space, agent);
    let all = notes(&dir);
    let Some((path, at)) = all.first().cloned() else { return Ok(json!({ "notes": 0 })) };
    let content = std::fs::read_to_string(dir.join(&path))?;
    // La dernière ligne écrite : une note s’allonge par le bas (`notebook_write` en ajout).
    let excerpt = content
        .lines()
        .map(|line| line.trim().trim_start_matches(['#', '-', '*', ' ']).trim())
        .filter(|line| !line.is_empty())
        .last()
        .map(|line| clip(line, NOTE_CHARS));
    Ok(json!({ "notes": all.len(), "last": { "path": path, "at": at, "excerpt": excerpt } }))
}

/// `roster.notebook` : les notes, puis le texte d’une note, en lecture seule.
fn notebook_read(state: &AppState, agent: &str, path: Option<String>) -> AppResult<Value> {
    let space = state.space()?;
    let dir = crate::agent_roster::notebook_dir(&space, agent);
    let Some(relative) = path else {
        let list: Vec<Value> = notes(&dir).into_iter().map(|(path, at)| json!({ "path": path, "at": at })).collect();
        return Ok(json!({ "notes": list }));
    };
    let file = crate::agent_roster::note_path(&dir, &relative)?;
    let content = match std::fs::read(&file) {
        Ok(bytes) => String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_NOTE_READ)]).to_string(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(AppError::new(format!("Le carnet n’a pas de note « {relative} ».")));
        }
        Err(error) => return Err(error.into()),
    };
    Ok(json!({ "path": relative, "content": content }))
}

// ---------------------------------------------------------------------------------------------------------------
// Activité
// ---------------------------------------------------------------------------------------------------------------

/// Activité des 7 derniers jours, à partir de `now` (ms) : tours commencés dans la période, de toutes ses
/// conversations (fil, anciens échanges, missions, automatisations).
fn activity(state: &AppState, space: &Space, agent: &str, now: i64) -> AppResult<Value> {
    let since = now - ACTIVITY_DAYS * 24 * 3_600_000;
    let since_text = chrono::DateTime::<chrono::Utc>::from_timestamp_millis(since)
        .map(|date| date.format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap_or_default();
    let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
    // Le moteur JSON de SQLite lit les tours sans charger chaque conversation en mémoire ici.
    let mut statement = db.prepare(
        "SELECT json_extract(t.value, '$.startedAt'), json_extract(t.value, '$.endedAt'), json_extract(t.value, '$.status'),
                json_extract(t.value, '$.usage.input'), json_extract(t.value, '$.usage.output')
         FROM conversations c, json_each(c.data, '$.turns') t
         WHERE c.space = ?1 AND c.updated_at >= ?2
           AND coalesce(json_extract(c.data, '$.agent'), 'alfred') = ?3
           AND json_extract(t.value, '$.startedAt') >= ?4",
    )?;
    let rows = statement.query_map(params![space.root.to_string_lossy(), since_text, agent, since], |row| {
        Ok((
            row.get::<_, Option<i64>>(0)?,
            row.get::<_, Option<i64>>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, Option<i64>>(3)?,
            row.get::<_, Option<i64>>(4)?,
        ))
    })?;
    let (mut turns, mut errors, mut work_ms, mut tokens, mut counted) = (0_i64, 0_i64, 0_i64, 0_i64, 0_i64);
    for row in rows {
        let (started, ended, status, input, output) = row?;
        turns += 1;
        if status.as_deref() == Some("error") {
            errors += 1;
        }
        if let (Some(started), Some(ended)) = (started, ended) {
            work_ms += (ended - started).max(0);
        }
        if let (Some(input), Some(output)) = (input, output) {
            tokens += input + output;
            counted += 1;
        }
    }
    // Jetons fiables : chaque tour de la période porte ceux de son harnais ; sinon la ligne est absente.
    let reliable = turns > 0 && counted == turns;
    Ok(json!({
        "days": ACTIVITY_DAYS, "turns": turns, "errors": errors, "workMs": work_ms,
        "tokens": if reliable { json!(tokens) } else { Value::Null },
    }))
}

/// `roster.panel` : les parties du panneau qui viennent du cœur, chacune avec sa panne.
pub fn panel(state: &AppState, agent: &str, now: i64) -> AppResult<Value> {
    checked_agent(agent)?;
    let space = state.space()?;
    Ok(json!({
        "agent": agent,
        "exchanges": part(|| exchanges(state, &space, agent)),
        "notebook": part(|| notebook(&space, agent)),
        "activity": part(|| activity(state, &space, agent, now)),
        // Activités en cours (AP-10), déjà en mémoire : le panneau les suit ensuite par `pill:activities`.
        "activities": crate::pill::activities::view_value(),
    }))
}

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if !COMMANDS.contains(&command) {
        return None;
    }
    let agent = match arg::<String>(args, "agent").and_then(|agent| checked_agent(&agent).map(|_| agent)) {
        Ok(agent) => agent,
        Err(error) => return Some(Err(error)),
    };
    let worker = state.clone();
    Some(match command {
        "roster.panel" => {
            crate::vault::blocking(move || panel(&worker, &agent, chrono::Utc::now().timestamp_millis())).await
        }
        _ => {
            let path = match opt_arg::<String>(args, "path") {
                Ok(path) => path,
                Err(error) => return Some(Err(error)),
            };
            crate::vault::blocking(move || notebook_read(&worker, &agent, path)).await
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clients::testing::{invoke, test_state};

    fn save_conversation(state: &AppState, id: &str, conversation: Value) {
        let db = state.app_db.lock().unwrap();
        let space = state.space().unwrap().root.to_string_lossy().to_string();
        db.execute(
            "INSERT INTO conversations (id, space, updated_at, data) VALUES (?1, ?2, ?3, ?4)",
            params![id, space, crate::app_db::now(), conversation.to_string()],
        )
        .unwrap();
    }

    fn turn(started: i64, ended: Option<i64>, status: &str, usage: Option<(i64, i64)>) -> Value {
        let mut turn = json!({ "id": format!("t{started}"), "startedAt": started, "status": status, "items": [],
            "user": { "text": "Bonjour" } });
        if let Some(ended) = ended {
            turn["endedAt"] = json!(ended);
        }
        if let Some((input, output)) = usage {
            turn["usage"] = json!({ "input": input, "output": output });
        }
        turn
    }

    /// Une seule commande rend les trois parties ; l’activité compte les tours de la période, leurs erreurs et leur
    /// durée, et les jetons seulement quand chaque tour porte ceux de son harnais.
    #[tokio::test(flavor = "multi_thread")]
    async fn one_command_reads_every_part_and_tokens_only_when_reliable() {
        let (state, _dir) = test_state();
        let saved = crate::agent_roster::save_by_user(&state, &json!({ "name": "Veille", "mission": "Surveille." })).unwrap();
        let veille = saved["id"].as_str().unwrap().to_string();
        let now = chrono::Utc::now().timestamp_millis();
        let hour = 3_600_000;
        save_conversation(&state, "c1", json!({ "id": "c1", "agent": veille, "turns": [
            turn(now - 2 * hour, Some(now - 2 * hour + 60_000), "done", Some((1_000, 200))),
            turn(now - hour, Some(now - hour + 30_000), "error", Some((500, 0))),
            // Hors période : ne compte pas.
            turn(now - 9 * 24 * hour, Some(now - 9 * 24 * hour + 10_000), "done", None),
        ] }));
        // Une conversation d’Alfred ne compte pas pour Veille.
        save_conversation(&state, "c2", json!({ "id": "c2", "turns": [turn(now - hour, Some(now), "done", None)] }));

        let read = invoke(&state, "roster.panel", json!({ "agent": veille })).await.unwrap();
        assert_eq!(read["activity"]["turns"], 2, "{read}");
        assert_eq!(read["activity"]["errors"], 1);
        assert_eq!(read["activity"]["workMs"], 90_000);
        assert_eq!(read["activity"]["tokens"], 1_700);
        assert_eq!(read["exchanges"]["items"], json!([]));
        // Activités en cours (AP-10) dans la même réponse : pas de lecture de plus à l’ouverture du panneau.
        assert!(read["activities"]["activities"].is_array(), "{read}");
        assert_eq!(read["notebook"]["notes"], 0);

        // Un tour sans jetons rapportés (OpenCode, tour d’avant) : la somme serait partielle, donc absente.
        save_conversation(&state, "c3", json!({ "id": "c3", "agent": veille, "turns": [turn(now - hour, Some(now), "done", None)] }));
        let partial = panel(&state, &veille, now).unwrap();
        assert_eq!(partial["activity"]["turns"], 3);
        assert!(partial["activity"]["tokens"].is_null(), "{partial}");
        // Alfred : sa seule conversation, sans jetons.
        let alfred = panel(&state, ALFRED, now).unwrap();
        assert_eq!(alfred["activity"]["turns"], 1);
        assert!(alfred["activity"]["tokens"].is_null());
    }

    /// Missions reçues et confiées, demandes de mission, échanges entre agents ; la dernière note du carnet ; le carnet
    /// se lit en entier pour l’utilisateur.
    #[tokio::test(flavor = "multi_thread")]
    async fn missions_exchanges_and_notebook() {
        let (state, _dir) = test_state();
        let mut ids = Vec::new();
        for (name, conversation) in [("Veille", "c-veille"), ("Compta", "c-compta")] {
            let saved = crate::agent_roster::save_by_user(&state, &json!({ "name": name, "mission": "Suit les devis." })).unwrap();
            let id = saved["id"].as_str().unwrap().to_string();
            crate::agent_roster::bind(&state, conversation, &id).unwrap();
            ids.push(id);
        }
        let (veille, compta) = (ids[0].clone(), ids[1].clone());
        crate::agent_tools::run_tool(&state, "c-veille", "ask_agent", &json!({ "agent": compta, "question": "Montant du devis X ?" }))
            .await
            .unwrap();
        crate::agent_tools::run_tool(&state, "c-veille", "request_mission", &json!({ "agent": compta, "mission": "Relancer le devis X.", "reason": "Impayé." }))
            .await
            .unwrap();
        crate::agent_roster::send_to_agent(&state, "c-alfred", &json!({ "agent": veille, "mission": "Trier les mails de la semaine." })).unwrap();

        let of_veille = panel(&state, &veille, chrono::Utc::now().timestamp_millis()).unwrap();
        let kinds: Vec<&str> = of_veille["exchanges"]["items"].as_array().unwrap().iter().map(|item| item["kind"].as_str().unwrap()).collect();
        assert!(kinds.contains(&"missionReceived"), "{of_veille}");
        assert!(kinds.contains(&"missionRequested"));
        assert!(kinds.contains(&"question"));
        let received = of_veille["exchanges"]["items"].as_array().unwrap().iter().find(|item| item["kind"] == "missionReceived").unwrap();
        assert_eq!(received["peerName"], "Alfred");
        assert_eq!(received["text"], "Trier les mails de la semaine.");
        let question = of_veille["exchanges"]["items"].as_array().unwrap().iter().find(|item| item["kind"] == "question").unwrap();
        assert_eq!(question["direction"], "out");
        assert_eq!(question["peerName"], "Compta");

        let of_alfred = panel(&state, ALFRED, chrono::Utc::now().timestamp_millis()).unwrap();
        let items = of_alfred["exchanges"]["items"].as_array().unwrap();
        let confided = items.iter().find(|item| item["kind"] == "missionConfided").unwrap();
        assert_eq!(confided["peerName"], "Veille");
        assert!(items.iter().any(|item| item["kind"] == "missionRequestReceived" && item["peerName"] == "Veille"));
        assert!(!items.iter().any(|item| item["kind"] == "question"), "Alfred ne lit pas les échanges des autres");

        // Carnet : deux notes, la plus récente donne sa dernière ligne.
        let dir = crate::agent_roster::notebook_dir(&state.space().unwrap(), &veille);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ancienne.md"), "Rien.\n").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(dir.join("clients.md"), "# Clients\n- Paul Martin préfère un appel avant toute relance.\n").unwrap();
        let read = invoke(&state, "roster.panel", json!({ "agent": veille })).await.unwrap();
        assert_eq!(read["notebook"]["notes"], 2);
        assert_eq!(read["notebook"]["last"]["path"], "clients.md");
        assert_eq!(read["notebook"]["last"]["excerpt"], "Paul Martin préfère un appel avant toute relance.");
        let list = invoke(&state, "roster.notebook", json!({ "agent": veille })).await.unwrap();
        assert_eq!(list["notes"][0]["path"], "clients.md");
        let note = invoke(&state, "roster.notebook", json!({ "agent": veille, "path": "clients.md" })).await.unwrap();
        assert!(note["content"].as_str().unwrap().contains("Paul Martin"));
        assert!(invoke(&state, "roster.notebook", json!({ "agent": veille, "path": "../agent.json" })).await.is_err());
        assert!(invoke(&state, "roster.panel", json!({ "agent": "../x" })).await.is_err());
    }

    /// Une partie en panne (base de l’espace illisible) se dit seule : les autres arrivent.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_broken_part_does_not_hide_the_others() {
        let (state, _dir) = test_state();
        let space = state.space().unwrap();
        let local = space.root.join(crate::space::LOCAL_DIR);
        std::fs::create_dir_all(&local).unwrap();
        // Un dossier à la place du fichier de la base : elle ne s’ouvre pas.
        let _ = std::fs::remove_file(local.join("data.sqlite"));
        std::fs::create_dir_all(local.join("data.sqlite")).unwrap();
        let read = panel(&state, ALFRED, chrono::Utc::now().timestamp_millis()).unwrap();
        assert!(read["exchanges"]["error"].is_string(), "{read}");
        assert_eq!(read["notebook"]["notes"], 0);
        assert_eq!(read["activity"]["turns"], 0);
    }
}
