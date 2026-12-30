//! Le fil d’un agent a un maximum (AP-122, `docs/agents-et-pastille.md`). Il garde ses échanges récents ; les plus vieux
//! vont dans des archives du même agent, une par mois. Rien n’est supprimé.
//!
//! - **Une archive** est une conversation comme une autre, marquée `archive` (`{ of, month, part, turns, noted }`). Son
//!   identifiant vient du fil et du mois : refaire un rangement coupé retombe sur la même.
//! - **D’un seul coup** : le fil et ses archives s’écrivent dans une même transaction. Un arrêt brutal laisse tout avant,
//!   ou tout après. Un message déjà dans l’archive n’y entre pas deux fois.
//! - **Sans retenir la base** : le fil se lit, puis se découpe hors du verrou. S’il a changé entre-temps, il attend le
//!   passage suivant.
//! - **Retrouvé** : chaque archive a sa note dans la mémoire (`echanges/`), si elle est active pour cet agent.

use chrono::{DateTime, Local};
use rusqlite::{params, OptionalExtension, TransactionBehavior};
use serde_json::{json, Map, Value};

use super::{header_of, save};
use crate::kernel::error::{opt_arg, AppResult};
use crate::kernel::state::AppState;

/// Échanges gardés dans le fil : le premier plafond atteint compte.
const KEPT_TURNS: usize = 500;
const KEPT_DAYS: i64 = 30;
/// Poids gardé : un fil chargé (gros résultats d’outils) l’atteint bien avant 500 échanges.
const KEPT_BYTES: usize = 3 * 1024 * 1024;
/// Poids d’une archive ; au-delà, le mois continue dans une deuxième.
const ARCHIVE_BYTES: usize = 4 * 1024 * 1024;
/// Échanges toujours gardés quand le fil n’a pas encore changé de session (une session en a 40 au plus).
const SESSION_TURNS: usize = 40;
const DAY_MS: i64 = 24 * 3_600_000;

/// Ce qui est au fil vivant, pas à une archive.
const LIVE_KEYS: [&str; 17] = [
    "turns", "thread", "session", "sessionId", "freshStart", "queued", "plan", "preview", "pendingQuestion", "autoTitle",
    "views", "view", "tab", "viewsHidden", "coordinator", "forkedFrom", "archivedUntil",
];

fn at(turn: &Value) -> i64 {
    turn["startedAt"].as_i64().unwrap_or(i64::MAX)
}

fn end(turn: &Value) -> i64 {
    turn["endedAt"].as_i64().unwrap_or_else(|| at(turn))
}

/// Combien d’échanges du début du fil partent. Jamais la session en cours, ni rien à partir d’un échange pas fini.
fn cut(thread: &Value, now: i64) -> usize {
    let Some(turns) = thread["turns"].as_array() else { return 0 };
    let session = thread["session"]["turn"].as_str().and_then(|id| turns.iter().position(|turn| turn["id"] == id));
    let live = session.unwrap_or_else(|| turns.len().saturating_sub(SESSION_TURNS));
    let mut kept = 0;
    let mut weight = 0;
    for turn in turns.iter().rev() {
        weight += turn.to_string().len();
        if kept == KEPT_TURNS || weight > KEPT_BYTES || at(turn) < now - KEPT_DAYS * DAY_MS {
            break;
        }
        kept += 1;
    }
    let unfinished = turns.iter().position(|turn| turn["status"] == "running" || !turn["untold"].is_null());
    (turns.len() - kept).min(live).min(unfinished.unwrap_or(turns.len()))
}

/// « 2026-11 », à l’heure du poste.
fn month(turn: &Value) -> String {
    let date = DateTime::from_timestamp_millis(at(turn)).unwrap_or_default().with_timezone(&Local);
    date.format("%Y-%m").to_string()
}

fn id_of(thread: &str, month: &str, part: usize) -> String {
    if part == 1 { format!("{thread}-{month}") } else { format!("{thread}-{month}-{part}") }
}

/// Une archive neuve : l’en-tête du fil, sans ce qui est au fil vivant.
fn blank(thread: &Value, month: &str, part: usize) -> Value {
    let mut fields: Map<String, Value> = thread.as_object().cloned().unwrap_or_default();
    for key in LIVE_KEYS {
        fields.remove(key);
    }
    let of = thread["id"].as_str().unwrap_or_default();
    fields.insert("id".into(), json!(id_of(of, month, part)));
    fields.insert("title".into(), json!(month));
    fields.insert("unread".into(), json!(false));
    fields.insert("archived".into(), json!(false));
    fields.insert("started".into(), json!(true));
    fields.insert("archive".into(), json!({ "of": of, "month": month, "part": part, "turns": 0 }));
    fields.insert("turns".into(), json!([]));
    Value::Object(fields)
}

/// Range `moved` dans les archives de leur mois. `known` rend une archive déjà gardée. Rend celles à écrire.
fn file(thread: &Value, moved: &[Value], known: &dyn Fn(&str) -> AppResult<Option<Value>>) -> AppResult<Vec<Value>> {
    let of = thread["id"].as_str().unwrap_or_default();
    let mut written: Vec<Value> = Vec::new();
    for group in moved.chunk_by(|left, right| month(left) == month(right)) {
        let month = month(&group[0]);
        // Toutes les parties du mois : un échange déjà rangé, dans l’une ou l’autre, n’y entre pas deux fois.
        let mut parts: Vec<Value> = Vec::new();
        while let Some(part) = match written.iter().position(|kept| kept["id"] == id_of(of, &month, parts.len() + 1)) {
            Some(index) => Some(written.remove(index)),
            None => known(&id_of(of, &month, parts.len() + 1))?,
        } {
            parts.push(part);
        }
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        for turn in parts.iter().flat_map(|part| part["turns"].as_array().into_iter().flatten()) {
            seen.extend(turn["id"].as_str().map(str::to_string));
        }
        if parts.is_empty() {
            parts.push(blank(thread, &month, 1));
        }
        let mut weight = parts.last().map_or(0, |part| part.to_string().len());
        for turn in group.iter().filter(|turn| turn["id"].as_str().is_some_and(|id| !seen.contains(id))) {
            let size = turn.to_string().len();
            if weight + size > ARCHIVE_BYTES && parts.last().is_some_and(|part| part["turns"].as_array().is_some_and(|turns| !turns.is_empty())) {
                parts.push(blank(thread, &month, parts.len() + 1));
                weight = 0;
            }
            weight += size;
            if let Some(turns) = parts.last_mut().and_then(|part| part["turns"].as_array_mut()) {
                turns.push(turn.clone());
            }
        }
        for mut part in parts {
            let Some(turns) = part["turns"].as_array().filter(|turns| !turns.is_empty()) else { continue };
            let (first, last, count) = (at(&turns[0]), turns.last().map(|turn| (end(turn), turn["status"].clone())), turns.len());
            let (last, status) = last.unwrap_or_default();
            if part["archive"]["turns"] == json!(count) {
                continue;
            }
            part["createdAt"] = json!(first);
            part["updatedAt"] = json!(last);
            part["lastStatus"] = status;
            part["archive"]["turns"] = json!(count);
            written.push(part);
        }
    }
    Ok(written)
}

/// La date d’une archive dans la base : celle de son dernier échange, pour qu’elle ne passe pas pour récente.
fn dated(archive: &Value) -> String {
    let last = DateTime::from_timestamp_millis(archive["updatedAt"].as_i64().unwrap_or_default()).unwrap_or_default();
    last.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn read(db: &rusqlite::Connection, id: &str) -> AppResult<Option<String>> {
    Ok(db.query_row("SELECT data FROM conversations WHERE id = ?1", [id], |row| row.get(0)).optional()?)
}

/// Range un fil. Rend les échanges partis et les en-têtes des archives ; `None` : rien à ranger, ou le fil vient de changer.
fn tidy_one(state: &AppState, space: &str, id: &str, now: i64) -> AppResult<Option<Value>> {
    let before = read(&*state.app_db()?, id)?;
    let Some(before) = before else { return Ok(None) };
    let mut thread: Value = serde_json::from_str(&before)?;
    let count = cut(&thread, now);
    if count == 0 {
        return Ok(None);
    }
    let Some(turns) = thread["turns"].as_array_mut() else { return Ok(None) };
    let moved: Vec<Value> = turns.drain(..count).collect();
    thread["archivedUntil"] = json!(moved.iter().map(end).max().unwrap_or_default());
    let archives = file(&thread, &moved, &|archive| Ok(read(&*state.app_db()?, archive)?.map(|text| serde_json::from_str(&text)).transpose()?))?;
    let texts: Vec<(String, String, String, String)> = archives
        .iter()
        .map(|archive| (archive["id"].as_str().unwrap_or_default().to_string(), archive.to_string(), header_of(archive), dated(archive)))
        .collect();
    let (text, header) = (thread.to_string(), header_of(&thread));

    let mut db = state.app_db()?;
    let write = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Un message est arrivé pendant le découpage : le fil attend le passage suivant.
    if read(&write, id)?.as_deref() != Some(before.as_str()) {
        return Ok(None);
    }
    for (archive, text, header, date) in &texts {
        save(&write, archive, space, text, header)?;
        write.execute("UPDATE conversations SET updated_at = ?2 WHERE id = ?1", params![archive, date])?;
    }
    // La date du fil ne change pas : il n’a rien reçu.
    write.execute("UPDATE conversations SET data = ?2, header = ?3 WHERE id = ?1", params![id, text, header])?;
    write.commit()?;
    let headers: Vec<Value> = texts.iter().filter_map(|(_, _, header, _)| serde_json::from_str(header).ok()).collect();
    Ok(Some(json!({
        "id": id,
        "turns": moved.iter().map(|turn| turn["id"].clone()).collect::<Vec<_>>(),
        "archivedUntil": thread["archivedUntil"],
        "archives": headers,
    })))
}

/// Les fils qui dépassent un plafond, sans découper leur texte ici : SQLite compte.
fn full_threads(db: &rusqlite::Connection, space: &str, now: i64) -> AppResult<Vec<String>> {
    let mut statement = db.prepare(
        "SELECT id FROM conversations
         WHERE space = ?1 AND json_extract(COALESCE(header, data), '$.thread') = 1
           AND COALESCE(json_extract(COALESCE(header, data), '$.archived'), 0) = 0
           AND (json_array_length(data, '$.turns') > ?2 OR length(CAST(data AS BLOB)) > ?3
                OR json_extract(data, '$.turns[0].startedAt') < ?4)",
    )?;
    let rows = statement.query_map(params![space, KEPT_TURNS as i64, KEPT_BYTES as i64, now - KEPT_DAYS * DAY_MS], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// `conversations.tidy` : range les fils de l’espace, sauf `busy` (un tour, une question ou un travail en cours). Un fil en
/// panne ne retient pas les autres.
pub(super) fn tidy(state: &AppState, args: &Value) -> AppResult<Value> {
    let busy: Vec<String> = opt_arg(args, "busy")?.unwrap_or_default();
    let (space, now) = (state.space()?.key(), chrono::Utc::now().timestamp_millis());
    let threads = full_threads(&*state.app_db()?, &space, now)?;
    let mut moved = Vec::new();
    for id in threads.iter().filter(|id| !busy.contains(id)) {
        match tidy_one(state, &space, id, now) {
            Ok(done) => moved.extend(done),
            Err(error) => log::error!("fil {id} non rangé : {}", error.message),
        }
    }
    if let Err(error) = note_all(state, &space) {
        log::warn!("archives non notées dans la mémoire : {}", error.message);
    }
    Ok(json!({ "moved": moved }))
}

/// L’agent d’une archive, sa source dans la mémoire, et la place de sa note.
fn note_place(header: &Value) -> (String, String, String) {
    let agent = header["agent"].as_str().unwrap_or(crate::agents::agent_roster::ALFRED).to_string();
    let source = if agent == crate::agents::agent_roster::ALFRED { crate::memory::api::AGENT_SOURCE.to_string() } else { format!("{}:{agent}", crate::memory::api::AGENT_SOURCE) };
    let place = format!("{}/{agent}/{}.md", crate::memory::api::EXCHANGES_DIR, header["id"].as_str().unwrap_or_default());
    (agent, source, place)
}

/// Les messages d’un échange, sans l’activité : ce que l’utilisateur et l’agent se sont dit.
fn said(turn: &Value, exchanges: &dyn crate::pill::api::Exchanges) -> String {
    let when = DateTime::from_timestamp_millis(at(turn)).unwrap_or_default().with_timezone(&Local);
    let replies: Vec<String> = turn["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["kind"] == "message")
        .filter_map(|item| item["content"].as_str())
        // La ligne du sujet, que personne ne voit, n’entre pas dans la mémoire (AP-143).
        .map(|text| exchanges.without_marks(text).trim().to_string())
        .filter(|text| !text.is_empty())
        .collect();
    format!("## {}\n\n**Demande** : {}\n\n{}\n", when.format("%Y-%m-%d %H:%M"), turn["user"]["text"].as_str().unwrap_or_default().trim(), replies.join("\n\n"))
}

/// Note dans la mémoire chaque archive qui a des échanges pas encore notés (`noted`). Une note oubliée par l’utilisateur
/// ne revient pas : seuls les échanges arrivés depuis y entrent.
fn note_all(state: &AppState, space: &str) -> AppResult<()> {
    let pending: Vec<(String, String)> = {
        let db = state.app_db()?;
        let mut statement = db.prepare(
            "SELECT id, header FROM conversations WHERE space = ?1 AND json_extract(header, '$.archive.of') IS NOT NULL
             AND COALESCE(json_extract(header, '$.archive.noted'), 0) < json_extract(header, '$.archive.turns')",
        )?;
        let rows = statement.query_map([space], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect::<Result<_, _>>()?
    };
    if pending.is_empty() {
        return Ok(());
    }
    let has_secret_module = !state.port::<dyn crate::ai::api::Secrecy>().secret_modules(state).is_empty();
    let exchanges = state.port::<dyn crate::pill::api::Exchanges>();
    for (id, header) in pending {
        let header: Value = serde_json::from_str(&header)?;
        let (agent, source, place) = note_place(&header);
        // Mémoire éteinte : la note s’écrira le jour où l’utilisateur l’active.
        if !state.port::<dyn crate::memory::api::Keeping>().notes(state, &source)? {
            continue;
        }
        // Un fil sur un modèle secret a pu lire un module secret ; la mémoire, elle, se lit par tout agent.
        if has_secret_module && state.port::<dyn crate::ai::api::Secrecy>().harness_secret(state, header["provider"].as_str().unwrap_or_default(), header["model"].as_str()) {
            continue;
        }
        let Some(text) = read(&*state.app_db()?, &id)? else { continue };
        let archive: Value = serde_json::from_str(&text)?;
        let name = crate::agents::agent_roster::find(state, &agent)?.map_or(agent, |found| found.definition.name);
        let turns = archive["turns"].as_array().cloned().unwrap_or_default();
        let noted = archive["archive"]["noted"].as_u64().unwrap_or_default() as usize;
        let body = |start: usize| turns.iter().skip(start).map(|turn| said(turn, exchanges.as_ref())).collect::<Vec<_>>().join("\n");
        let month = archive["archive"]["month"].as_str().unwrap_or_default();
        let known = state.port::<dyn crate::memory::api::Keeping>().has_file(state, &place)?;
        state.port::<dyn crate::memory::api::Keeping>().keep_exchanges(state, &source, &place, &format!("{name} · {month}"), month, &body(if known { 0 } else { noted }))?;
        state.app_db()?.execute(
            "UPDATE conversations SET data = json_set(data, '$.archive.noted', ?2), header = json_set(header, '$.archive.noted', ?2) WHERE id = ?1",
            params![id, turns.len() as i64],
        )?;
    }
    Ok(())
}

/// Une archive supprimée par l’utilisateur quitte aussi la mémoire.
pub(super) fn forget(state: &AppState, header: &Value) -> AppResult<()> {
    if header["archive"]["of"].is_null() {
        return Ok(());
    }
    state.port::<dyn crate::memory::api::Keeping>().drop_file(state, &note_place(header).2)
}

#[cfg(test)]
#[path = "archives_tests.rs"]
mod tests;
