//! La base de la délégation (`delegation`) : les coordinatrices et leurs tâches, dans la base de l’espace. Ce fichier
//! lit et écrit ; la règle qui décide reste dans `delegation`.

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use crate::agents::delegation::Action;
use crate::agents::session::Harness;
use crate::kernel::clock::now_millis;
use crate::kernel::error::AppResult;
use crate::kernel::space::Space;

/// Colonnes ajoutées après coup (héritage du harnais, reprises) : une table d’avant les reçoit.
const ADDED_COLUMNS: &[(&str, &str, &str)] = &[
    ("_alfred_agent_coordinators", "provider", "TEXT"),
    ("_alfred_agent_coordinators", "model", "TEXT"),
    ("_alfred_agent_coordinators", "effort", "TEXT"),
    ("_alfred_agent_tasks", "effort", "TEXT"),
    ("_alfred_agent_tasks", "resumes", "INTEGER NOT NULL DEFAULT 0"),
    // Actions de la coordinatrice que la coquille doit exécuter (`Action`, en JSON).
    ("_alfred_agent_tasks", "actions", "TEXT"),
    // Consigne envoyée au délégué relancé dans sa conversation.
    ("_alfred_agent_tasks", "instruction", "TEXT"),
    // Conversation du délégué archivée par la coordinatrice.
    ("_alfred_agent_tasks", "archived", "INTEGER NOT NULL DEFAULT 0"),
    // Module dont la tâche porte le travail : son harnais, son modèle, son périmètre (`module`).
    ("_alfred_agent_tasks", "module", "TEXT"),
    // Agent d’Alfred qui mène la tâche (`send_to_agent`, AP-8) : sa conversation est la sienne. Pour le délégué d’un
    // agent à fiche, cet agent lui-même (AP-22).
    ("_alfred_agent_tasks", "agent", "TEXT"),
    // Automatisation dont un passage a confié la tâche (AP-25), ou `tache:<id>` du délégué qui l’a confiée ;
    // `passage_done` quand ce passage ou cette tâche a fini.
    ("_alfred_agent_tasks", "passage", "TEXT"),
    ("_alfred_agent_tasks", "passage_done", "INTEGER NOT NULL DEFAULT 0"),
    // Mission menée dans le fil unique de son agent (AP-46) : `conversation` est ce fil, pas celle d’un délégué.
    ("_alfred_agent_tasks", "in_thread", "INTEGER NOT NULL DEFAULT 0"),
    // Tour de la coordinatrice qui a confié la tâche : arrêter Alfred suit la chaîne par lui (AP-80). Absent : la
    // tâche n’est rattachée à aucune mission.
    ("_alfred_agent_tasks", "asked_in", "TEXT"),
    // Coordinatrice marquée par l’utilisateur ou par une page (`agents.coordinator.set`), et non devenue coordinatrice à
    // sa première mission : seule elle lance encore des workers en conversations à part (AP-87).
    ("_alfred_agent_coordinators", "marked", "INTEGER NOT NULL DEFAULT 0"),
];

pub(in crate::agents) fn open(space: &Space) -> AppResult<Connection> {
    let db = space.open_database()?;
    // `provider`, `model`, `effort` : le harnais de la coordinatrice (`remember_harness`), ce que la tâche précise.
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS _alfred_agent_coordinators (
           conversation TEXT PRIMARY KEY, cwd TEXT NOT NULL, max_mode TEXT NOT NULL, since INTEGER NOT NULL,
           provider TEXT, model TEXT, effort TEXT);
         CREATE TABLE IF NOT EXISTS _alfred_agent_tasks (
           id TEXT PRIMARY KEY, coordinator TEXT NOT NULL, request_id TEXT, key TEXT NOT NULL, goal TEXT NOT NULL,
           cwd TEXT NOT NULL, mode TEXT NOT NULL, depends TEXT NOT NULL, provider TEXT, model TEXT,
           status TEXT NOT NULL, conversation TEXT, summary TEXT, report TEXT, artifacts TEXT, questions TEXT,
           position INTEGER NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, effort TEXT);
         CREATE INDEX IF NOT EXISTS _alfred_agent_tasks_coordinator ON _alfred_agent_tasks (coordinator, position);",
    )?;
    for (table, column, kind) in ADDED_COLUMNS {
        let query = format!("SELECT 1 FROM pragma_table_info('{table}') WHERE name = ?1");
        if !db.prepare(&query)?.exists([column])? {
            db.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {kind};"))?;
        }
    }
    Ok(db)
}

/// Une conversation est-elle la tâche déléguée d’une autre ? Le fil d’un agent qui mène une mission (AP-46) n’en est
/// pas une : il reste son fil, avec ses droits.
pub(in crate::agents) fn is_delegate(db: &Connection, conversation: &str) -> AppResult<bool> {
    Ok(db
        .query_row("SELECT 1 FROM _alfred_agent_tasks WHERE conversation = ?1 AND in_thread = 0", [conversation], |_| Ok(()))
        .optional()?
        .is_some())
}

/// Garde le harnais de la coordinatrice : ses tâches le reprennent même quand sa session est fermée.
pub(in crate::agents) fn remember_harness(db: &Connection, coordinator: &str, harness: &Harness) -> AppResult<()> {
    db.execute(
        "UPDATE _alfred_agent_coordinators SET provider = ?2, model = ?3, effort = ?4 WHERE conversation = ?1",
        params![coordinator, harness.provider, harness.model, harness.effort],
    )?;
    Ok(())
}

const TASK_COLUMNS: &str = "id, coordinator, key, goal, cwd, mode, depends, provider, model, status, conversation, \
     summary, artifacts, questions, effort, archived, module, agent, in_thread";

pub(in crate::agents) fn task_row(row: &rusqlite::Row) -> rusqlite::Result<Value> {
    let parse = |text: Option<String>| text.and_then(|text| serde_json::from_str::<Value>(&text).ok());
    Ok(json!({
        "id": row.get::<_, String>(0)?,
        "coordinator": row.get::<_, String>(1)?,
        "key": row.get::<_, String>(2)?,
        "goal": row.get::<_, String>(3)?,
        "cwd": row.get::<_, String>(4)?,
        "mode": row.get::<_, String>(5)?,
        "dependsOn": parse(Some(row.get::<_, String>(6)?)).unwrap_or(json!([])),
        "provider": row.get::<_, Option<String>>(7)?,
        "model": row.get::<_, Option<String>>(8)?,
        "status": row.get::<_, String>(9)?,
        "conversation": row.get::<_, Option<String>>(10)?,
        "summary": row.get::<_, Option<String>>(11)?,
        "artifacts": parse(row.get(12)?).unwrap_or(json!([])),
        "questions": parse(row.get(13)?).unwrap_or(json!([])),
        "effort": row.get::<_, Option<String>>(14)?,
        "archived": row.get::<_, Option<i64>>(15)?.unwrap_or(0) != 0,
        "module": row.get::<_, Option<String>>(16)?,
        "agent": row.get::<_, Option<String>>(17)?,
        "thread": row.get::<_, i64>(18)? != 0,
    }))
}

pub(in crate::agents) fn tasks_of(db: &Connection, coordinator: &str) -> AppResult<Vec<Value>> {
    let mut statement = db.prepare(&format!(
        "SELECT {TASK_COLUMNS} FROM _alfred_agent_tasks WHERE coordinator = ?1 ORDER BY position"
    ))?;
    let rows = statement.query_map([coordinator], task_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub(in crate::agents) fn actions_of(db: &Connection, id: &str) -> AppResult<Vec<Action>> {
    let text: Option<String> =
        db.query_row("SELECT actions FROM _alfred_agent_tasks WHERE id = ?1", [id], |row| row.get(0)).optional()?.flatten();
    Ok(text.map(|text| serde_json::from_str(&text)).transpose()?.unwrap_or_default())
}

pub(in crate::agents) fn set_actions(db: &Connection, id: &str, actions: &[Action]) -> AppResult<()> {
    let text = if actions.is_empty() { None } else { Some(serde_json::to_string(actions)?) };
    db.execute("UPDATE _alfred_agent_tasks SET actions = ?2 WHERE id = ?1", params![id, text])?;
    Ok(())
}

// --- Coordinatrices ----------------------------------------------------------------------------------------------

pub(in crate::agents) fn save_coordinator(db: &Connection, conversation: &str, cwd: &str, max_mode: &str, marked: bool) -> AppResult<()> {
    db.execute(
        "INSERT INTO _alfred_agent_coordinators (conversation, cwd, max_mode, since, marked) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (conversation) DO UPDATE SET cwd = excluded.cwd, max_mode = excluded.max_mode,
           marked = max(marked, excluded.marked)",
        params![conversation, cwd, max_mode, now_millis(), marked],
    )?;
    Ok(())
}

pub(in crate::agents) fn forget_coordinator(db: &Connection, conversation: &str) -> AppResult<()> {
    db.execute("DELETE FROM _alfred_agent_coordinators WHERE conversation = ?1", [conversation])?;
    Ok(())
}

pub(in crate::agents) fn is_coordinator(db: &Connection, conversation: &str) -> bool {
    db.query_row("SELECT 1 FROM _alfred_agent_coordinators WHERE conversation = ?1", [conversation], |_| Ok(()))
        .optional()
        .ok()
        .flatten()
        .is_some()
}

/// Dossier, mode le plus large et marque de la coordinatrice.
pub(in crate::agents) fn coordinator_settings(db: &Connection, coordinator: &str) -> AppResult<Option<(String, String, bool)>> {
    Ok(db
        .query_row("SELECT cwd, max_mode, marked FROM _alfred_agent_coordinators WHERE conversation = ?1", [coordinator], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .optional()?)
}

pub(in crate::agents) fn kept_harness(db: &Connection, coordinator: &str) -> AppResult<Option<Harness>> {
    Ok(db
        .query_row(
            "SELECT provider, model, effort FROM _alfred_agent_coordinators WHERE conversation = ?1 AND provider IS NOT NULL",
            [coordinator],
            |row| Ok(Harness { provider: row.get(0)?, model: row.get(1)?, effort: row.get(2)? }),
        )
        .optional()?)
}

pub(in crate::agents) fn coordinators(db: &Connection) -> AppResult<Vec<String>> {
    let mut statement = db.prepare("SELECT conversation FROM _alfred_agent_coordinators")?;
    let rows = statement.query_map([], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

// --- Lire les tâches ---------------------------------------------------------------------------------------------

/// Conversations des délégués, sauf les fils d’agents et les tâches portées par un module.
pub(in crate::agents) fn delegate_conversations(db: &Connection) -> AppResult<Vec<String>> {
    let mut statement =
        db.prepare("SELECT conversation FROM _alfred_agent_tasks WHERE conversation IS NOT NULL AND in_thread = 0 AND module IS NULL")?;
    let rows = statement.query_map([], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Dernière tâche que mène cette conversation de délégué (pas le fil d’un agent).
pub(in crate::agents) fn delegate_task(db: &Connection, conversation: &str) -> AppResult<Option<String>> {
    Ok(db
        .query_row(
            "SELECT id FROM _alfred_agent_tasks WHERE conversation = ?1 AND in_thread = 0 ORDER BY created_at DESC LIMIT 1",
            [conversation],
            |row| row.get(0),
        )
        .optional()?)
}

pub(in crate::agents) fn coordinator_of(db: &Connection, conversation: &str) -> AppResult<Option<String>> {
    Ok(db
        .query_row(
            "SELECT coordinator FROM _alfred_agent_tasks
         WHERE conversation = ?1 AND (in_thread = 0 OR status IN ('running', 'interrupted')) ORDER BY created_at DESC LIMIT 1",
            [conversation],
            |row| row.get(0),
        )
        .optional()?)
}

pub(in crate::agents) fn request_count(db: &Connection, coordinator: &str, request: &str) -> AppResult<i64> {
    Ok(db.query_row(
        "SELECT count(*) FROM _alfred_agent_tasks WHERE coordinator = ?1 AND request_id = ?2",
        params![coordinator, request],
        |row| row.get(0),
    )?)
}

pub(in crate::agents) fn last_position(db: &Connection, coordinator: &str) -> AppResult<i64> {
    Ok(db.query_row(
        "SELECT coalesce(max(position), 0) FROM _alfred_agent_tasks WHERE coordinator = ?1",
        [coordinator],
        |row| row.get(0),
    )?)
}

/// Tâches d’un passage de `coordinator` qui n’est pas clos.
pub(in crate::agents) fn passage_tasks(db: &Connection, coordinator: &str) -> AppResult<Vec<String>> {
    let mut statement = db.prepare(
        "SELECT id FROM _alfred_agent_tasks WHERE coordinator = ?1 AND passage IS NOT NULL AND passage_done = 0
             ORDER BY position",
    )?;
    let rows = statement.query_map([coordinator], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub(in crate::agents) fn open_passage_coordinators(db: &Connection) -> AppResult<Vec<String>> {
    let mut statement = db.prepare(
        "SELECT DISTINCT coordinator FROM _alfred_agent_tasks WHERE passage IS NOT NULL AND passage_done = 0",
    )?;
    let rows = statement.query_map([], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub(in crate::agents) fn running_delegates(db: &Connection, coordinator: &str) -> AppResult<Vec<String>> {
    let mut statement = db.prepare(
        "SELECT conversation FROM _alfred_agent_tasks WHERE coordinator = ?1 AND status = 'running' AND conversation IS NOT NULL",
    )?;
    let rows = statement.query_map([coordinator], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub(in crate::agents) fn running_tasks(db: &Connection) -> AppResult<Vec<String>> {
    let mut statement = db.prepare("SELECT id FROM _alfred_agent_tasks WHERE status = 'running'")?;
    let rows = statement.query_map([], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// (identifiant, coordinatrice, statut, conversation) des tâches qui ont une action en attente.
pub(in crate::agents) fn tasks_with_actions(db: &Connection) -> AppResult<Vec<(String, String, String, Option<String>)>> {
    let mut statement = db.prepare(
        "SELECT id, coordinator, status, conversation FROM _alfred_agent_tasks WHERE actions IS NOT NULL
             ORDER BY coordinator, position",
    )?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Tâches prêtes ou interrompues, avec le nombre de reprises et la consigne de relance.
pub(in crate::agents) fn pending_tasks(db: &Connection) -> AppResult<Vec<(Value, i64, Option<String>)>> {
    let mut statement = db.prepare(&format!(
        "SELECT {TASK_COLUMNS}, resumes, instruction FROM _alfred_agent_tasks WHERE status IN ('ready', 'interrupted')
         ORDER BY coordinator, position"
    ))?;
    let rows = statement.query_map([], |row| Ok((task_row(row)?, row.get::<_, Option<i64>>(19)?.unwrap_or(0), row.get(20)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// (identifiant, coordinatrice, statut, titre) des tâches d’un agent.
pub(in crate::agents) fn tasks_of_agent(db: &Connection, agent: &str) -> AppResult<Vec<(String, String, String, String)>> {
    let mut statement = db.prepare("SELECT coordinator, id, key, status FROM _alfred_agent_tasks WHERE agent = ?1 ORDER BY created_at")?;
    let rows = statement.query_map([agent], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?, row.get::<_, String>(3)?))
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub(in crate::agents) fn in_thread(db: &Connection, id: &str) -> AppResult<bool> {
    Ok(db.query_row("SELECT in_thread FROM _alfred_agent_tasks WHERE id = ?1", [id], |row| row.get(0))?)
}

pub(in crate::agents) fn status_of(db: &Connection, id: &str) -> AppResult<String> {
    Ok(db.query_row("SELECT status FROM _alfred_agent_tasks WHERE id = ?1", [id], |row| row.get(0))?)
}

pub(in crate::agents) fn coordinator_of_task(db: &Connection, id: &str) -> AppResult<String> {
    Ok(db.query_row("SELECT coordinator FROM _alfred_agent_tasks WHERE id = ?1", [id], |row| row.get(0))?)
}

pub(in crate::agents) fn asked_in(db: &Connection, id: &str) -> rusqlite::Result<Option<String>> {
    db.query_row("SELECT asked_in FROM _alfred_agent_tasks WHERE id = ?1", [id], |row| row.get(0))
}

pub(in crate::agents) fn key_of(db: &Connection, id: &str) -> rusqlite::Result<String> {
    db.query_row("SELECT key FROM _alfred_agent_tasks WHERE id = ?1", [id], |row| row.get(0))
}

pub(in crate::agents) fn running_coordinator(db: &Connection, conversation: &str) -> AppResult<Option<String>> {
    Ok(db
        .query_row(
            "SELECT coordinator FROM _alfred_agent_tasks WHERE conversation = ?1 AND status = 'running'",
            [conversation],
            |row| row.get(0),
        )
        .optional()?)
}

pub(in crate::agents) fn coordinator_and_agent(db: &Connection, id: &str) -> AppResult<Option<(String, Option<String>)>> {
    Ok(db
        .query_row("SELECT coordinator, agent FROM _alfred_agent_tasks WHERE id = ?1", [id], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?)
}

/// (coordinatrice, module, agent) d’une tâche dont la conversation se rattache.
pub(in crate::agents) fn attachment(db: &Connection, id: &str) -> AppResult<Option<(String, Option<String>, Option<String>)>> {
    Ok(db
        .query_row("SELECT coordinator, module, agent FROM _alfred_agent_tasks WHERE id = ?1", [id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .optional()?)
}

/// Ce qu’il faut d’une tâche pour recevoir son rapport.
pub(in crate::agents) struct Reported {
    pub coordinator: String,
    pub key: String,
    pub cwd: String,
    pub status: String,
    pub module: Option<String>,
    pub agent: Option<String>,
    pub passage: Option<String>,
    pub since: i64,
}

pub(in crate::agents) fn reported(db: &Connection, id: &str) -> AppResult<Option<Reported>> {
    Ok(db
        .query_row("SELECT coordinator, key, cwd, status, module, agent, passage, created_at FROM _alfred_agent_tasks WHERE id = ?1", [id], |row| {
            Ok(Reported {
                coordinator: row.get(0)?,
                key: row.get(1)?,
                cwd: row.get(2)?,
                status: row.get(3)?,
                module: row.get(4)?,
                agent: row.get(5)?,
                passage: row.get(6)?,
                since: row.get(7)?,
            })
        })
        .optional()?)
}

/// La conversation du délégué ; `None` aussi pour une mission menée dans le fil d’un agent.
pub(in crate::agents) fn delegate_conversation(db: &Connection, id: &str) -> AppResult<Option<String>> {
    Ok(db
        .query_row("SELECT conversation FROM _alfred_agent_tasks WHERE id = ?1 AND in_thread = 0", [id], |row| row.get(0))
        .optional()?
        .flatten())
}

pub(in crate::agents) fn remaining_count(db: &Connection, coordinator: &str) -> AppResult<i64> {
    Ok(db.query_row(
        "SELECT count(*) FROM _alfred_agent_tasks WHERE coordinator = ?1 AND status IN ('waiting', 'ready', 'running', 'interrupted')",
        [coordinator],
        |row| row.get(0),
    )?)
}

/// (coordinatrice, titre, module, création) d’une tâche dont la suite arrive.
pub(in crate::agents) fn followed_up(db: &Connection, id: &str) -> AppResult<Option<(String, String, Option<String>, i64)>> {
    Ok(db
        .query_row("SELECT coordinator, key, module, created_at FROM _alfred_agent_tasks WHERE id = ?1", [id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .optional()?)
}

/// (identifiant, dépendances, titre) des tâches qui attendent leurs dépendances.
pub(in crate::agents) fn waiting_tasks(db: &Connection, coordinator: &str) -> AppResult<Vec<(String, String, String)>> {
    let mut statement = db.prepare("SELECT id, depends, key FROM _alfred_agent_tasks WHERE coordinator = ?1 AND status = 'waiting'")?;
    let rows = statement.query_map([coordinator], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// (rapport complet, module) d’une tâche de la coordinatrice.
pub(in crate::agents) fn report_of(db: &Connection, coordinator: &str, id: &str) -> AppResult<Option<(Option<String>, Option<String>)>> {
    Ok(db
        .query_row(
            "SELECT report, module FROM _alfred_agent_tasks WHERE id = ?1 AND coordinator = ?2",
            params![id, coordinator],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

/// (statut, conversation, archivage) d’une tâche de la coordinatrice.
pub(in crate::agents) fn owned(db: &Connection, coordinator: &str, id: &str) -> AppResult<Option<(String, Option<String>, i64)>> {
    Ok(db
        .query_row(
            "SELECT status, conversation, archived FROM _alfred_agent_tasks WHERE id = ?1 AND coordinator = ?2",
            params![id, coordinator],
            |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, Option<i64>>(2)?.unwrap_or(0))),
        )
        .optional()?)
}

/// (statut, conversation, fil d’agent) d’une tâche à arrêter.
pub(in crate::agents) fn stoppable(db: &Connection, coordinator: &str, id: &str) -> AppResult<(String, Option<String>, bool)> {
    Ok(db.query_row(
        "SELECT status, conversation, in_thread FROM _alfred_agent_tasks WHERE id = ?1 AND coordinator = ?2",
        params![id, coordinator],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?)
}

/// La conversation est-elle archivée ? `db` est la base d’Alfred, pas celle de l’espace.
pub(in crate::agents) fn conversation_archived(db: &Connection, conversation: &str) -> bool {
    db.query_row("SELECT json_extract(data, '$.archived') FROM conversations WHERE id = ?1", [conversation], |row| {
        row.get::<_, Option<i64>>(0)
    })
    .optional()
    .ok()
    .flatten()
    .flatten()
    .is_some_and(|archived| archived != 0)
}

/// Une tâche dont l’arrêt de la coordinatrice peut devoir suivre la chaîne.
pub(in crate::agents) struct Known {
    pub id: String,
    pub coordinator: String,
    pub working: bool,
    pub running: bool,
    pub conversation: Option<String>,
    pub thread: bool,
    pub asked_in: Option<String>,
}

/// Les tâches hors des passages d’automatisation. `working` : les statuts qui comptent comme au travail.
pub(in crate::agents) fn chain_tasks(db: &Connection, working: &[&str]) -> AppResult<Vec<Known>> {
    let mut statement = db.prepare(
        "SELECT id, coordinator, status, conversation, in_thread, asked_in FROM _alfred_agent_tasks
             WHERE passage IS NULL OR passage LIKE 'tache:%'",
    )?;
    let rows = statement.query_map([], |row| {
        let status: String = row.get(2)?;
        Ok(Known {
            id: row.get(0)?,
            coordinator: row.get(1)?,
            working: working.contains(&status.as_str()),
            running: status == "running",
            conversation: row.get(3)?,
            thread: row.get(4)?,
            asked_in: row.get(5)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Délégués en conversation à part, avec leur coordinatrice, leur titre et leur statut.
pub(in crate::agents) fn delegate_links(db: &Connection) -> AppResult<Vec<Value>> {
    let mut statement = db.prepare("SELECT conversation, coordinator, key, status FROM _alfred_agent_tasks WHERE conversation IS NOT NULL AND in_thread = 0")?;
    let rows = statement.query_map([], |row| {
        Ok(json!({ "conversation": row.get::<_, String>(0)?, "coordinator": row.get::<_, String>(1)?,
                   "key": row.get::<_, String>(2)?, "status": row.get::<_, String>(3)? }))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn quoted(statuses: &[&str]) -> String {
    statuses.iter().map(|status| format!("'{status}'")).collect::<Vec<_>>().join(", ")
}

pub(in crate::agents) fn working_count(db: &Connection, coordinator: &str, working: &[&str]) -> rusqlite::Result<i64> {
    let working = quoted(working);
    db.query_row(
        &format!("SELECT count(*) FROM _alfred_agent_tasks WHERE coordinator = ?1 AND status IN ({working})"),
        [coordinator],
        |row| row.get(0),
    )
}

/// (coordinatrice, finies, en tout), comptées depuis la plus ancienne tâche encore au travail.
pub(in crate::agents) fn progress(db: &Connection, working: &[&str]) -> AppResult<Vec<(String, usize, usize)>> {
    let working = quoted(working);
    let query = format!(
        "SELECT coordinator, COUNT(*), SUM(CASE WHEN status IN ({working}) THEN 1 ELSE 0 END) FROM _alfred_agent_tasks AS task
         WHERE created_at >= (SELECT MIN(created_at) FROM _alfred_agent_tasks AS other
                              WHERE other.coordinator = task.coordinator AND other.status IN ({working}))
         GROUP BY coordinator ORDER BY coordinator"
    );
    let mut statement = db.prepare(&query)?;
    let rows = statement.query_map([], |row| {
        let total: i64 = row.get(1)?;
        let busy: i64 = row.get(2)?;
        Ok((row.get::<_, String>(0)?, usize::try_from(total - busy).unwrap_or(0), usize::try_from(total).unwrap_or(0)))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

// --- Écrire les tâches -------------------------------------------------------------------------------------------

pub(in crate::agents) struct NewTask<'a> {
    pub id: &'a str,
    pub coordinator: &'a str,
    pub request_id: Option<&'a str>,
    pub key: &'a str,
    pub goal: &'a str,
    pub cwd: &'a str,
    pub mode: &'a str,
    pub depends: &'a str,
    pub harness: &'a Harness,
    pub status: &'a str,
    pub position: i64,
    pub now: i64,
    pub module: Option<&'a str>,
    pub agent: Option<&'a str>,
    pub passage: Option<&'a str>,
    pub asked_in: Option<&'a str>,
}

pub(in crate::agents) fn insert_task(db: &Connection, task: &NewTask<'_>) -> AppResult<()> {
    db.execute(
        "INSERT INTO _alfred_agent_tasks (id, coordinator, request_id, key, goal, cwd, mode, depends, provider, model,
               status, position, created_at, updated_at, effort, module, agent, passage, asked_in)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?13, ?14, ?15, ?16, ?17, ?18)",
        params![
            task.id,
            task.coordinator,
            task.request_id,
            task.key,
            task.goal,
            task.cwd,
            task.mode,
            task.depends,
            task.harness.provider,
            task.harness.model,
            task.status,
            task.position,
            task.now,
            task.harness.effort,
            task.module,
            task.agent,
            task.passage,
            task.asked_in,
        ],
    )?;
    Ok(())
}

pub(in crate::agents) fn set_summary(db: &Connection, id: &str, summary: &str) -> AppResult<()> {
    db.execute("UPDATE _alfred_agent_tasks SET summary = ?2 WHERE id = ?1", params![id, summary])?;
    Ok(())
}

pub(in crate::agents) fn close_passage(db: &Connection, coordinator: &str) -> AppResult<()> {
    db.execute(
        "UPDATE _alfred_agent_tasks SET passage_done = 1 WHERE coordinator = ?1 AND passage IS NOT NULL AND passage_done = 0",
        [coordinator],
    )?;
    Ok(())
}

pub(in crate::agents) fn interrupt_task(db: &Connection, id: &str, reason: &str) -> AppResult<()> {
    db.execute(
        "UPDATE _alfred_agent_tasks SET status = 'interrupted', summary = ?2, updated_at = ?3 WHERE id = ?1",
        params![id, reason, now_millis()],
    )?;
    Ok(())
}

/// La tâche en cours de cette conversation passe interrompue ; rend le nombre de tâches touchées.
pub(in crate::agents) fn interrupt_conversation(db: &Connection, conversation: &str, reason: &str) -> AppResult<usize> {
    Ok(db.execute(
        "UPDATE _alfred_agent_tasks SET status = 'interrupted', summary = ?2, updated_at = ?3
             WHERE conversation = ?1 AND status = 'running'",
        params![conversation, reason, now_millis()],
    )?)
}

/// Une tâche finie repart avec ce complément de consigne.
pub(in crate::agents) fn ready_again(db: &Connection, id: &str, instruction: &str) -> AppResult<()> {
    db.execute(
        "UPDATE _alfred_agent_tasks SET status = 'ready', resumes = 0, updated_at = ?3,
                   instruction = CASE WHEN instruction IS NULL THEN ?2 ELSE instruction || char(10) || char(10) || ?2 END
                 WHERE id = ?1",
        params![id, instruction, now_millis()],
    )?;
    Ok(())
}

pub(in crate::agents) fn keep_running(db: &Connection, id: &str) -> AppResult<()> {
    db.execute("UPDATE _alfred_agent_tasks SET status = 'running', summary = NULL WHERE id = ?1", [id])?;
    Ok(())
}

pub(in crate::agents) fn mark_running(db: &Connection, id: &str) -> AppResult<()> {
    db.execute("UPDATE _alfred_agent_tasks SET status = 'running', updated_at = ?2 WHERE id = ?1", params![id, now_millis()])?;
    Ok(())
}

/// La tâche part ; `resume` compte une reprise de plus.
pub(in crate::agents) fn start_task(db: &Connection, id: &str, resume: bool) -> AppResult<()> {
    db.execute(
        "UPDATE _alfred_agent_tasks SET status = 'running', resumes = resumes + ?3, instruction = NULL, updated_at = ?2
             WHERE id = ?1",
        params![id, now_millis(), i64::from(resume)],
    )?;
    Ok(())
}

pub(in crate::agents) fn set_conversation(db: &Connection, id: &str, conversation: &str, thread: bool) -> AppResult<()> {
    db.execute("UPDATE _alfred_agent_tasks SET conversation = ?2, in_thread = ?3 WHERE id = ?1", params![id, conversation, thread])?;
    Ok(())
}

pub(in crate::agents) fn keep_report(
    db: &Connection,
    id: &str,
    status: &str,
    summary: &str,
    report: &str,
    artifacts: &str,
    questions: &str,
) -> AppResult<()> {
    db.execute(
        "UPDATE _alfred_agent_tasks SET status = ?2, summary = ?3, report = ?4, artifacts = ?5, questions = ?6, updated_at = ?7
         WHERE id = ?1",
        params![id, status, summary, report, artifacts, questions, now_millis()],
    )?;
    Ok(())
}

pub(in crate::agents) fn mark_ready(db: &Connection, id: &str) -> AppResult<()> {
    db.execute("UPDATE _alfred_agent_tasks SET status = 'ready' WHERE id = ?1", [id])?;
    Ok(())
}

pub(in crate::agents) fn cancel_dependent(db: &Connection, id: &str) -> AppResult<()> {
    db.execute(
        "UPDATE _alfred_agent_tasks SET status = 'cancelled', summary = 'Annulée : une tâche dont elle dépend n’a pas réussi.' WHERE id = ?1",
        [id],
    )?;
    Ok(())
}

/// `in_place` : dans la conversation du délégué ; sinon une conversation neuve.
pub(in crate::agents) fn relaunch_task(db: &Connection, coordinator: &str, id: &str, extra: Option<&str>, in_place: bool) -> AppResult<()> {
    db.execute(
        "UPDATE _alfred_agent_tasks SET status = 'ready', resumes = 0, updated_at = ?5,
           conversation = CASE WHEN ?4 THEN conversation ELSE NULL END,
           archived = CASE WHEN ?4 THEN archived ELSE 0 END,
           instruction = CASE WHEN ?4 THEN ?3 ELSE NULL END,
           goal = CASE WHEN ?3 IS NULL THEN goal ELSE goal || char(10) || char(10) || 'Précision de la coordinatrice : ' || ?3 END
         WHERE id = ?1 AND coordinator = ?2",
        params![id, coordinator, extra, in_place, now_millis()],
    )?;
    Ok(())
}

pub(in crate::agents) fn extend_goal(db: &Connection, coordinator: &str, id: &str, addition: &str) -> AppResult<()> {
    db.execute(
        "UPDATE _alfred_agent_tasks SET goal = goal || char(10) || char(10) || ?3, updated_at = ?4
             WHERE id = ?1 AND coordinator = ?2",
        params![id, coordinator, addition, now_millis()],
    )?;
    Ok(())
}

pub(in crate::agents) fn cancel_task(db: &Connection, coordinator: &str, id: &str, reason: &str) -> AppResult<()> {
    db.execute(
        "UPDATE _alfred_agent_tasks SET status = 'cancelled', summary = ?3, instruction = NULL, updated_at = ?4
         WHERE id = ?1 AND coordinator = ?2",
        params![id, coordinator, reason, now_millis()],
    )?;
    Ok(())
}

pub(in crate::agents) fn mark_archived(db: &Connection, id: &str) -> AppResult<()> {
    db.execute("UPDATE _alfred_agent_tasks SET archived = 1 WHERE id = ?1", [id])?;
    Ok(())
}
