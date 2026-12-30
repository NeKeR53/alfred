//! Supervision d’une automatisation par son agent responsable, sans qu’il soit sur le chemin de chaque passage
//! (A-27 à A-32, `docs/automatisations.md`) : le compte rendu de chaque passage, déposé chez lui sans lancer de tour ;
//! son réveil sur exception ; sa revue régulière, qui applique sa correction ; les alertes de
//! l’utilisateur. Les passages d’agent passent par le chemin de l’étape agent (`run_agent`), avec ses limites (A-15).

use chrono::Datelike;

use super::*;
use super::api::Responsible;

/// Comptes rendus gardés par automatisation.
const REPORTS_KEPT: i64 = 200;
/// Sortie d’une étape gardée dans un compte rendu, en caractères.
const STEP_OUTPUT_KEPT: usize = 600;
/// Heure des revues (A-29), en heure locale : chaque jour, ou chaque lundi.
const REVIEW_AT: (u32, u32) = (8, 30);
/// Durée d’un tour d’exception ou de revue, en minutes.
const SUPERVISION_MINUTES: u32 = 15;
/// Comptes rendus confiés à une revue, au plus.
const REVIEW_REPORTS: i64 = 50;
/// Champs d’une sortie de fonction qui disent ce qu’elle a créé (A-28) : un lien, une clé, un numéro.
const CREATED_LINKS: [&str; 5] = ["url", "link", "href", "webUrl", "htmlUrl"];
const CREATED_KEYS: [&str; 4] = ["key", "number", "ticket", "id"];

// ---------------------------------------------------------------------------------------------------------------
// Agent responsable (A-27)
// ---------------------------------------------------------------------------------------------------------------

/// Ce qui décide du responsable en vigueur : les fiches valides et les automatisations qu’elles prennent pour
/// déclencheurs (AP-6).
#[derive(Debug, Default)]
pub struct Owners {
    triggers: HashMap<String, String>,
    known: HashSet<String>,
}

impl Owners {
    fn from_roster(roster: &[crate::agent_roster::Agent]) -> Self {
        let readable = roster.iter().filter(|agent| agent.error.is_none());
        Self::from_sheets(&readable.map(|agent| Responsible { id: agent.definition.id.clone(), built_in: agent.built_in, triggers: agent.definition.triggers.clone() }).collect::<Vec<_>>())
    }

    fn from_sheets(agents: &[Responsible]) -> Self {
        let mut owners = Self::default();
        for agent in agents {
            owners.known.insert(agent.id.clone());
            if agent.built_in {
                continue;
            }
            for trigger in &agent.triggers {
                owners.triggers.entry(trigger.clone()).or_insert_with(|| agent.id.clone());
            }
        }
        owners
    }
}

/// Fiches de l’espace, lues sans tenir la base des automatisations (les fiches la prennent aussi).
pub fn trigger_owners(state: &AppState) -> Owners {
    crate::agent_roster::all(state).map(|roster| Owners::from_roster(&roster)).unwrap_or_default()
}

/// Responsable en vigueur : celui choisi, sinon (ancienne forme) l’agent que nommait son étape, sinon l’agent dont elle
/// lance un script gardé (AP-97), sinon la fiche qui la nomme, sinon Alfred. Un agent qui n’existe plus rend la main à
/// Alfred. L’agent qu’un script lance (A-36) se lit dans le compte rendu : il n’est connu qu’au passage.
pub fn owner_of(automation: &Automation, owners: &Owners) -> String {
    let launched = automation.action.legacy_agent();
    let chosen = automation
        .owner
        .as_deref()
        .or(launched)
        // A-38 : une automatisation d’agenda va à l’agent de sa source.
        .or_else(|| automation.trigger.source_agent())
        .map(str::to_string)
        .or_else(|| automation.action.script_agent().map(str::to_string))
        .or_else(|| owners.triggers.get(&automation.id).cloned());
    match chosen {
        Some(owner) if owners.known.contains(&owner) => owner,
        _ => crate::agent_roster::ALFRED.to_string(),
    }
}

pub(super) fn owner_name(state: &AppState, owner: &str) -> String {
    crate::agent_roster::find(state, owner).ok().flatten().map(|agent| agent.definition.name).unwrap_or_else(|| owner.to_string())
}

// ---------------------------------------------------------------------------------------------------------------
// Comptes rendus (A-28)
// ---------------------------------------------------------------------------------------------------------------

/// Compte rendu d’un passage, rangé chez son responsable.
#[derive(Debug, Clone)]
pub struct Report {
    pub id: i64,
    owner: String,
    value: Value,
}

fn reports_table(db: &Connection) -> AppResult<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS automation_reports (
            id INTEGER PRIMARY KEY AUTOINCREMENT, space TEXT NOT NULL, automation TEXT NOT NULL, owner TEXT NOT NULL,
            at TEXT NOT NULL, status TEXT NOT NULL, report TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS automation_reports_by_owner ON automation_reports (space, owner, id);
         CREATE INDEX IF NOT EXISTS automation_reports_by_automation ON automation_reports (space, automation, id);",
    )?;
    Ok(())
}

fn short(value: &Value) -> Value {
    let text = value.to_string();
    if text.chars().count() <= STEP_OUTPUT_KEPT {
        value.clone()
    } else {
        json!({ "truncated": true, "preview": text.chars().take(STEP_OUTPUT_KEPT).collect::<String>() })
    }
}

/// Décisions d’une étape `ai.decide` : sa réponse et sa certitude.
fn decisions(steps: &[Value]) -> Vec<Value> {
    steps
        .iter()
        .filter(|step| step["status"] == "ok")
        .filter_map(|step| {
            let output = step["output"].as_object()?;
            let answer = output.get("answer")?;
            let sure = output.get("confidence").or_else(|| output.get("probability"))?;
            Some(json!({
                "step": step["step"],
                "label": step["label"],
                "answer": answer,
                "confidence": output.get("confidence"),
                "probability": output.get("probability"),
                "certainty": sure,
            }))
        })
        .collect()
}

/// Ce que les fonctions ont créé, d’après leur sortie : un lien, une clé ou un numéro (heuristique, A-28).
fn created(steps: &[Value]) -> Vec<Value> {
    let mut found = Vec::new();
    for step in steps.iter().filter(|step| step["status"] == "ok" && step["label"].as_str().is_some_and(|label| label.contains('/'))) {
        let Some(output) = step["output"].as_object() else { continue };
        let link = CREATED_LINKS.iter().find_map(|key| output.get(*key).and_then(Value::as_str).filter(|url| url.starts_with("http")));
        let key = CREATED_KEYS.iter().find_map(|key| match output.get(*key) {
            Some(Value::String(text)) if !text.is_empty() && text.chars().count() <= 80 => Some(json!(text)),
            Some(Value::Number(number)) => Some(json!(number)),
            _ => None,
        });
        if link.is_some() || key.is_some() {
            found.push(json!({ "step": step["step"], "label": step["label"], "key": key, "url": link }));
        }
        if found.len() >= 10 {
            break;
        }
    }
    found
}

/// Le compte rendu en quelques lignes, pour l’agent et pour la conversation que « Reprendre avec » ouvre.
fn text_of(report: &Value) -> String {
    let mut lines = Vec::new();
    let name = report["name"].as_str().unwrap_or_default();
    let trigger = report["trigger"].as_str().unwrap_or_default();
    let outcome = match report["status"].as_str() {
        Some("error") => format!("échec : {}", report["error"].as_str().unwrap_or_default()),
        Some("stopped") => "arrêté par l’utilisateur".to_string(),
        Some("unanswered") => "arrêté, la question à l’utilisateur est restée sans réponse".to_string(),
        _ => "réussi".to_string(),
    };
    lines.push(format!("Passage de l’automatisation « {name} » ({}), le {} : {outcome}.", report["automation"].as_str().unwrap_or_default(), report["at"].as_str().unwrap_or_default()));
    lines.push(format!("Déclencheur : {trigger}."));
    if let Some(said) = report["agent"].as_str() {
        lines.push(said.to_string());
    }
    for step in report["steps"].as_array().into_iter().flatten() {
        let label = step["label"].as_str().unwrap_or_default();
        let n = &step["step"];
        let line = match step["status"].as_str() {
            Some("skipped") => format!("Étape {n} ({label}) : passée, {}.", step["why"].as_str().unwrap_or_default()),
            Some("error") => format!("Étape {n} ({label}) : échec, {}.", step["error"].as_str().unwrap_or_default()),
            Some("unanswered") => format!("Étape {n} ({label}) : sans réponse."),
            _ => format!("Étape {n} ({label}) : réussie, sortie {}.", step["output"]),
        };
        lines.push(line);
        if let Some(stopped) = step["stopped"].as_str() {
            lines.push(format!("Arrêt après l’étape {n} : {stopped}."));
        }
    }
    for decision in report["decisions"].as_array().into_iter().flatten() {
        lines.push(format!("Décision de l’étape {} : {} (certitude {}).", decision["step"], decision["answer"], decision["certainty"]));
    }
    for item in report["created"].as_array().into_iter().flatten() {
        let what = [item["key"].as_str().map(str::to_string).or_else(|| item["key"].as_i64().map(|n| n.to_string())), item["url"].as_str().map(str::to_string)]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
        lines.push(format!("Créé par l’étape {} : {what}.", item["step"]));
    }
    if let Some(output) = report.get("output").filter(|output| !output.is_null()) {
        lines.push(format!("Sortie : {output}."));
    }
    if let Some(conversation) = report["conversation"].as_str() {
        lines.push(format!("Conversation de l’agent : {conversation}."));
    }
    lines.join("\n")
}

/// Range le compte rendu du passage chez son responsable. Aucun tour d’agent ne part (A-28).
#[allow(clippy::too_many_arguments)]
pub(super) fn report(
    state: &AppState,
    space: &Space,
    automation: &Automation,
    trigger: &str,
    result: &AppResult<Value>,
    trace: &Trace,
    conversation: Option<&str>,
    duration: Option<u64>,
) -> Option<Report> {
    let owner = owner_of(automation, &trigger_owners(state));
    let steps: Vec<Value> = trace
        .steps
        .iter()
        .map(|step| {
            let mut step = step.clone();
            if let Some(output) = step.get("output").cloned() {
                step["output"] = short(&output);
            }
            step
        })
        .collect();
    let status = match result {
        Err(_) => "error",
        Ok(_) if trace.stopped => "stopped",
        Ok(_) if trace.unanswered => "unanswered",
        Ok(_) => "ok",
    };
    let mut value = json!({
        "automation": automation.id,
        "name": automation.name,
        "owner": owner,
        "at": crate::app_db::now(),
        "trigger": trigger,
        "status": status,
        "durationMs": duration,
        "steps": steps,
        "decisions": decisions(&trace.steps),
        "created": created(&trace.steps),
        "conversation": conversation,
        "agent": trace.said,
    });
    match result {
        Ok(output) if !matches!(automation.action, Action::Steps { .. }) => value["output"] = short(output),
        Err(error) => value["error"] = json!(error.message),
        _ => {}
    }
    value["text"] = json!(text_of(&value));
    let stored = (|| -> AppResult<i64> {
        let db = lock_db(state)?;
        reports_table(&db)?;
        let key = space.key();
        db.execute(
            "INSERT INTO automation_reports (space, automation, owner, at, status, report) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![key, automation.id, owner, value["at"].as_str(), status, value.to_string()],
        )?;
        let id = db.last_insert_rowid();
        db.execute(
            "DELETE FROM automation_reports WHERE space = ?1 AND automation = ?2 AND id NOT IN
               (SELECT id FROM automation_reports WHERE space = ?1 AND automation = ?2 ORDER BY id DESC LIMIT ?3)",
            params![key, automation.id, REPORTS_KEPT],
        )?;
        Ok(id)
    })();
    match stored {
        Ok(id) => {
            value["id"] = json!(id);
            Some(Report { id, owner, value })
        }
        Err(error) => {
            log::warn!("compte rendu de l’automatisation {} non rangé : {}", automation.id, error.message);
            None
        }
    }
}

fn report_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let id: i64 = row.get(0)?;
    let text: String = row.get(1)?;
    let mut value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    value["id"] = json!(id);
    Ok(value)
}

/// Comptes rendus, du plus récent au plus ancien : d’une automatisation, d’un responsable, depuis une date.
fn read_reports(db: &Connection, space: &str, automation: Option<&str>, owner: Option<&str>, since: Option<&str>, limit: i64) -> AppResult<Vec<Value>> {
    reports_table(db)?;
    let mut statement = db.prepare(
        "SELECT id, report FROM automation_reports WHERE space = ?1 AND (?2 IS NULL OR automation = ?2)
           AND (?3 IS NULL OR owner = ?3) AND (?4 IS NULL OR at >= ?4) ORDER BY id DESC LIMIT ?5",
    )?;
    let rows = statement.query_map(params![space, automation, owner, since, limit], report_row)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Outil `automation_reports` : un agent à fiche lit les comptes rendus des automatisations dont il est responsable,
/// Alfred ceux de toutes. Rien n’est lancé.
pub fn reports_for_agent(state: &AppState, conversation: &str, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    let agent = crate::agent_roster::agent_of(state, conversation);
    let automation: Option<String> = opt_arg(args, "automation")?;
    let limit = opt_arg::<i64>(args, "limit")?.unwrap_or(10).clamp(1, 50);
    let owner = (agent != crate::agent_roster::ALFRED).then_some(agent.as_str());
    let db = lock_db(state)?;
    let reports = read_reports(&db, &space.key(), automation.as_deref(), owner, None, limit)?;
    Ok(json!({
        "reports": reports.iter().map(|report| json!({
            "id": report["id"],
            "automation": report["automation"],
            "at": report["at"],
            "status": report["status"],
            "text": report["text"],
        })).collect::<Vec<_>>(),
        "next": if reports.is_empty() {
            "Aucun compte rendu : aucune automatisation dont tu es responsable n’a tourné, ou celle-ci n’existe pas (`alfred list_automations`)."
        } else {
            "Chaque compte rendu dit le déclencheur, les étapes, les décisions et leur certitude, et ce qui a été créé."
        },
    }))
}

/// Compte rendu d’un passage pour « Reprendre avec <agent> » (A-31) : le dernier, ou celui demandé. Sans compte
/// rendu (passage d’avant A-28), un résumé du dernier passage connu.
pub fn report_for_user(state: &AppState, space: &Space, id: &str, report: Option<i64>) -> AppResult<Value> {
    let owners = trigger_owners(state);
    let db = lock_db(state)?;
    let key = space.key();
    let automation = existing(&db, &key, id)?;
    let owner = owner_of(&automation, &owners);
    let found = match report {
        Some(report) => {
            reports_table(&db)?;
            db.query_row(
                "SELECT id, report FROM automation_reports WHERE space = ?1 AND automation = ?2 AND id = ?3",
                params![key, id, report],
                report_row,
            )
            .optional()?
        }
        None => read_reports(&db, &key, Some(id), None, None, 1)?.into_iter().next(),
    };
    drop(db);
    let text = match &found {
        Some(report) => report["text"].as_str().unwrap_or_default().to_string(),
        None => {
            let status = match automation.last_status.as_deref() {
                Some("error") => format!("échec : {}", automation.last_error.as_deref().unwrap_or_default()),
                Some("ok") => "réussi".into(),
                Some("stopped" | "running") => "arrêté".into(),
                Some(other) => other.to_string(),
                None => "aucun passage".into(),
            };
            format!(
                "Automatisation « {} » ({id}) : {}. Dernier passage : {}, {status}. Pas de compte rendu détaillé.",
                automation.name,
                automation.action.label(),
                automation.last_run_at.as_deref().unwrap_or("jamais"),
            )
        }
    };
    Ok(json!({
        "automation": id,
        "name": automation.name,
        "owner": owner,
        "ownerName": owner_name(state, &owner),
        "report": found.as_ref().map(|report| report["id"].clone()),
        "at": found.as_ref().map(|report| report["at"].clone()),
        "status": found.as_ref().map(|report| report["status"].clone()).unwrap_or_else(|| json!(automation.last_status)),
        "text": text,
    }))
}

// ---------------------------------------------------------------------------------------------------------------
// Après un passage : alertes (A-32) et exception confiée au responsable (A-28)
// ---------------------------------------------------------------------------------------------------------------

/// Le passage d’avant celui de ce compte rendu a-t-il échoué ?
fn failed_before(db: &Connection, space: &str, automation: &str, report: i64) -> bool {
    db.query_row(
        "SELECT status = 'error' FROM automation_reports WHERE space = ?1 AND automation = ?2 AND id < ?3 ORDER BY id DESC LIMIT 1",
        params![space, automation, report],
        |row| row.get(0),
    )
    .unwrap_or(false)
}

/// Annonce à la coquille : `failure`, `acted`, ou `recovered` (une écoute a repris, A-35).
pub(super) fn alert(state: &AppState, automation: &Automation, report: &Report, kind: &str, error: Option<&str>) {
    state.emit(
        "automation:alert",
        json!({
            "kind": kind,
            "automation": automation.id,
            "name": automation.name,
            "owner": report.owner,
            "ownerName": owner_name(state, &report.owner),
            "error": error.map(crate::i18n::translate),
            "report": report.id,
        }),
    );
}

/// Fin d’un passage libéré par le filet (AP-185) : l’alerte « n’a pas été fait » est déjà partie. Le responsable
/// reprend le travail si l’exception lui est confiée, comme après un échec.
pub(super) fn after_death(state: &Arc<AppState>, automation: &Automation, report: Report, error: &AppError) {
    if automation.supervision.exceptions {
        wake(state, automation, report, crate::i18n::fr(format!("a échoué : {}", error.message)), Purpose::Exception);
    }
}

/// Après le passage : le premier échec d’une panne prévient toujours l’utilisateur ; « Me prévenir quand elle agit » le prévient d’une
/// action ; une exception réveille le responsable si elle lui est confiée. Un passage normal ne lance aucun tour.
pub(super) fn after_run(state: &Arc<AppState>, space: &Space, automation: &Automation, result: &AppResult<Value>, trace: &Trace, report: Report) {
    // Arrêté par l’utilisateur (AP-66) : il le sait. Ni alerte, ni reprise par le responsable.
    if trace.stopped {
        return;
    }
    let key = space.key();
    let alert = |kind: &str, error: Option<&str>| alert(state, automation, &report, kind, error);
    // Alfred montre une action, sauf si le passage a déjà donné sa nouvelle ; et un échec, une fois tant qu’il
    // dure (AP-63) : le compteur de l’agent et l’Historique gardent les suivants.
    let activity = state.port::<dyn crate::pill::api::Activity>();
    let spoke = [Some(automation.id.as_str()), report.value["conversation"].as_str()]
        .into_iter()
        .flatten()
        .fold(false, |spoke, run| activity.take_told(run) || spoke);
    let attention = state.port::<dyn crate::pill::api::Attention>();
    let tell = |title: String, body: Option<String>, failed: bool| {
        attention.tell(
            state,
            crate::pill::api::News {
                agent: &report.owner,
                title: &crate::i18n::translate(&title),
                body: body.as_deref(),
                failed,
                ..Default::default()
            },
        );
    };
    if result.is_ok() && super::net::mended(state, &key, &automation.id) {
        tell(crate::i18n::fr(format!("« {} » a repris", automation.name)), None, false);
        alert("recovered", None);
    }
    match result {
        Err(error) => {
            let known = lock_db(state).ok().is_some_and(|db| {
                db.query_row(
                    "SELECT unseen_failure = '1' FROM automations WHERE space = ?1 AND id = ?2",
                    params![key, automation.id],
                    |row| row.get::<_, Option<bool>>(0),
                )
                .ok()
                .flatten()
                .unwrap_or(false)
                    // La panne dure : la voir ne la fait pas revenir au passage suivant (AP-63).
                    || failed_before(&db, &key, &automation.id, report.id)
            });
            if !known {
                tell(crate::i18n::fr(format!("L’automatisation « {} » a échoué", automation.name)), Some(crate::i18n::translate(&error.message)), true);
            }
            let flagged = lock_db(state).and_then(|db| {
                db.execute("UPDATE automations SET unseen_failure = '1' WHERE space = ?1 AND id = ?2", params![key, automation.id])?;
                Ok(())
            });
            if let Err(error) = flagged {
                log::warn!("échec de l’automatisation {} non signalé : {}", automation.id, error.message);
            }
            state.emit(crate::agent_roster::CHANGED, Value::Null);
            if !known {
                alert("failure", Some(&error.message));
            }
        }
        Ok(_) if automation.supervision.notify && trace.acted && !trace.unanswered => {
            // Le passage a déjà parlé : sa nouvelle suffit, dans la pastille comme dans la cloche.
            if !spoke {
                tell(crate::i18n::fr(format!("L’automatisation « {} » a agi", automation.name)), None, false);
                alert("acted", None);
            }
        }
        Ok(_) => {}
    }
    if !automation.supervision.exceptions || trace.unanswered {
        return;
    }
    let why = match result {
        Err(error) => Some(crate::i18n::fr(format!("a échoué : {}", error.message))),
        Ok(_) => automation.supervision.exception_if.as_deref().and_then(|condition| {
            let steps = match &automation.action {
                Action::Steps { steps } => steps.len(),
                _ => 1,
            };
            let parsed = parse_condition(condition, steps).ok()?;
            holds(&parsed, &trace.context).then(|| crate::i18n::fr(format!("remplit la condition d’exception « {condition} »")))
        }),
    };
    if let Some(why) = why {
        wake(state, automation, report, why, Purpose::Exception);
    }
}

/// Lance le responsable pour une exception ou une revue : une conversation neuve, par le chemin de l’étape agent
/// (A-15 : fonctions de l’espace, rien qui change sa structure ; activité dans la pastille). Une seule à la fois par
/// automatisation.
fn wake(state: &Arc<AppState>, automation: &Automation, report: Report, why: String, purpose: Purpose) {
    let (state, automation) = (state.clone(), automation.clone());
    crate::blocking::spawn(async move {
        let Ok(space) = state.space() else { return };
        let key = space.key();
        let what = if purpose == Purpose::Review { crate::i18n::fr("revue") } else { crate::i18n::fr("exception") };
        let Some(_slot) = Slot::take(&state, &key, &format!("{}:superviser", automation.id)) else {
            let summary = crate::i18n::fr(format!("{what} non confiée : l’agent responsable s’en occupe déjà"));
            crate::functions::journal(&state, "automation", &automation.id, true, None, &summary, None);
            return;
        };
        // Le filet (AP-185) lui laisse le temps de son tour.
        _slot.1.expect(Duration::from_secs(u64::from(SUPERVISION_MINUTES) * 60 + 90));
        let owner = report.owner.clone();
        if owner != crate::agent_roster::ALFRED {
            let problem = crate::blocking::run(|| -> Option<String> {
                let db = lock_db(&state).ok()?;
                crate::agent_roster::automation_problem(&db, &space, &owner)
            });
            if let Some(problem) = problem {
                let summary = crate::i18n::fr(format!("{what} non confiée à l’agent {owner}"));
                crate::functions::journal(&state, "automation", &automation.id, false, None, &summary, Some(&json!({ "error": problem })));
                return;
            }
        }
        let instruction = match purpose {
            Purpose::Review => review_instruction(&automation, &why),
            _ => format!(
                "Le passage de l’automatisation « {} » {why}. Tu en es responsable. Son compte rendu est sous « Données de l’automatisation ». \
Examine ce qui s’est passé. Si le travail n’a pas été fait, fais-le avec les fonctions de l’espace, sans rien refaire de ce qui a réussi. \
Si l’automatisation elle-même est à corriger, dis-le dans ton compte rendu : l’utilisateur décidera.",
                automation.name
            ),
        };
        let run = AgentRun {
            agent: (owner != crate::agent_roster::ALFRED).then_some(owner.as_str()),
            instruction: &instruction,
            max_minutes: SUPERVISION_MINUTES,
            conversation: None,
            page: None,
            purpose,
        };
        let started = Instant::now();
        let (result, conversation) = run_agent(&state, &space, &automation, run, report.value.clone()).await;
        let summary = crate::i18n::fr(format!("{what} confiée à l’agent {owner}"));
        let mut detail = json!({ "conversation": conversation, "report": report.id, "why": why });
        match &result {
            Ok(output) => detail["output"] = kept_output(output),
            Err(error) => detail["error"] = json!(error.message),
        }
        let duration = Some(started.elapsed().as_millis() as u64);
        crate::functions::journal(&state, "automation", &automation.id, result.is_ok(), duration, &summary, Some(&detail));
        state.emit("automations:changed", Value::Null);
    });
}

// ---------------------------------------------------------------------------------------------------------------
// Revue régulière (A-29)
// ---------------------------------------------------------------------------------------------------------------

fn review_instruction(automation: &Automation, period: &str) -> String {
    format!(
        "Revue {period} de l’automatisation « {name} » (identifiant « {id} »), dont tu es responsable. Sa définition et les comptes rendus de ses passages sont sous « Données de l’automatisation ». \
Repère ce qui se répète : échecs, décisions peu sûres, questions restées sans réponse, travail refait à la main. \
Si une correction aiderait, applique-en une seule : `alfred create_automation` avec `id` « {id} », la définition corrigée et `reason` (une phrase qui dit ce qui se répète et ce que la correction change). \
Elle s’applique tout de suite ; la version d’avant reste au Journal. Si tout va bien, ne change rien. Termine par un compte rendu de trois lignes au plus.",
        name = automation.name,
        id = automation.id,
    )
}

/// La revue de l’automatisation est-elle due à cette minute ?
fn review_due(automation: &Automation, minute: NaiveDateTime) -> bool {
    let at = (minute.hour(), minute.minute()) == REVIEW_AT;
    match automation.supervision.review {
        Review::Never => false,
        Review::Daily => at,
        Review::Weekly => at && minute.weekday() == chrono::Weekday::Mon,
    }
}

/// Un réveil de la boucle du planning : lance la revue de chaque automatisation active dont c’est l’heure, si elle a
/// tourné depuis la dernière. Une revue ne part qu’une fois par minute prévue, même après un redémarrage.
pub(super) fn reviews(state: &Arc<AppState>, space: &Space, all: &[Automation], minute: NaiveDateTime) {
    let key = space.key();
    for automation in all.iter().filter(|automation| automation.is_active() && review_due(automation, minute)) {
        let fired_key = format!("{key}\u{0}{}\u{0}revue", automation.id);
        let already = fired().lock().ok().and_then(|map| map.get(&fired_key).copied()) == Some(minute)
            || automation.last_review.as_deref().and_then(to_local).map(minute_of) == Some(minute);
        if already {
            continue;
        }
        if let Ok(mut map) = fired().lock() {
            map.insert(fired_key, minute);
        }
        let days = if automation.supervision.review == Review::Weekly { 7 } else { 1 };
        let since = automation
            .last_review
            .clone()
            .unwrap_or_else(|| (Utc::now() - chrono::Duration::days(days)).format("%Y-%m-%dT%H:%M:%SZ").to_string());
        let read = lock_db(state).and_then(|db| {
            db.execute(
                "UPDATE automations SET last_review = ?3 WHERE space = ?1 AND id = ?2",
                params![key, automation.id, crate::app_db::now()],
            )?;
            read_reports(&db, &key, Some(&automation.id), None, Some(&since), REVIEW_REPORTS)
        });
        let reports = match read {
            Ok(reports) => reports,
            Err(error) => {
                log::warn!("revue de l’automatisation {} non lancée : {}", automation.id, error.message);
                continue;
            }
        };
        // Rien n’a tourné depuis la dernière revue : rien à revoir, aucun tour.
        if reports.is_empty() {
            continue;
        }
        let owner = owner_of(automation, &trigger_owners(state));
        let context = json!({
            "automation": {
                "id": automation.id, "name": automation.name, "action": automation.action,
                "trigger": automation.trigger, "supervision": automation.supervision,
            },
            "since": since,
            "reports": reports.iter().map(|report| json!({ "id": report["id"], "at": report["at"], "status": report["status"], "text": report["text"] })).collect::<Vec<_>>(),
        });
        let period = if days == 7 { crate::i18n::fr("hebdomadaire") } else { crate::i18n::fr("quotidienne") };
        let report = Report { id: reports[0]["id"].as_i64().unwrap_or_default(), owner, value: context };
        wake(state, automation, report, period.to_string(), Purpose::Review);
    }
}

/// Correction de la revue (outil `create_automation` dans le périmètre `automatisation:<id>:revue`) : vérifiée comme
/// une création, puis appliquée tout de suite dans tout mode (2026-12-22, `docs/garde-fous.md`). La version d’avant
/// reste au Journal.
pub fn apply_correction(state: &AppState, reviewer: &str, reviewed: &str, args: &Value) -> AppResult<Value> {
    // La raison va au Journal ; absente, elle ne retient pas la correction.
    let reason: String = opt_arg::<String>(args, "reason")?.unwrap_or_default().trim().chars().take(300).collect();
    let space = state.space()?;
    let (previous, candidate) = {
        let db = lock_db(state)?;
        let previous = existing(&db, &space.key(), reviewed)?;
        let mut candidate = from_args(args, Some(&previous), "agent", &[])?;
        candidate.action.qualify_scripts(&space, reviewer);
        (previous, candidate)
    };
    if candidate.fingerprint(&space) == previous.fingerprint(&space) && candidate.name == previous.name && candidate.supervision == previous.supervision {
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
    let title = crate::i18n::fr(format!("Correction appliquée à « {} »", previous.name));
    crate::functions::journal(state, "agent", &format!("automation:{reviewed}"), true, None, &title, Some(&json!({ "reason": reason, "before": before })));
    state.emit(
        "agent:notice",
        json!({ "title": crate::i18n::tr(&title), "description": crate::i18n::tr("La version d’avant reste au Journal.") }),
    );
    Ok(json!({
        "status": "applied",
        "id": reviewed,
        "next": "La correction est appliquée ; la version d’avant reste au Journal. Dis-le dans ton compte rendu.",
    }))
}

// ---------------------------------------------------------------------------------------------------------------
// Échecs pas encore vus (A-32)
// ---------------------------------------------------------------------------------------------------------------

/// Échecs pas encore vus, par responsable : le compteur de son entrée dans le menu.
pub fn unseen_failures(state: &AppState, roster: &[crate::agent_roster::Agent]) -> HashMap<String, usize> {
    counted(state, &Owners::from_roster(roster))
}

pub fn unseen_failures_of(state: &AppState, agents: &[Responsible]) -> HashMap<String, usize> {
    counted(state, &Owners::from_sheets(agents))
}

fn counted(state: &AppState, owners: &Owners) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    let Some(space) = state.try_space() else { return counts };
    let Ok(all) = lock_db(state).and_then(|db| load_all(&db, &space.key())) else { return counts };
    for automation in all.iter().filter(|automation| automation.unseen_failure) {
        *counts.entry(owner_of(automation, owners)).or_insert(0) += 1;
    }
    counts
}

/// L’utilisateur a vu les échecs : tous, ou ceux d’un responsable.
pub fn seen(state: &AppState, space: &Space, owner: Option<&str>) -> AppResult<Value> {
    let owners = trigger_owners(state);
    let db = lock_db(state)?;
    let key = space.key();
    let mut cleared = 0;
    for automation in load_all(&db, &key)?.iter().filter(|automation| automation.unseen_failure) {
        if owner.is_some_and(|owner| owner != owner_of(automation, &owners)) {
            continue;
        }
        cleared += db.execute("UPDATE automations SET unseen_failure = NULL WHERE space = ?1 AND id = ?2", params![key, automation.id])?;
    }
    drop(db);
    if cleared > 0 {
        state.emit(crate::agent_roster::CHANGED, Value::Null);
        state.emit("automations:changed", Value::Null);
    }
    Ok(json!({ "cleared": cleared }))
}

#[cfg(all(test, unix))]
pub(super) fn read_reports_for_test(db: &Connection, space: &str, automation: &str) -> Vec<Value> {
    read_reports(db, space, Some(automation), None, None, 100).unwrap()
}

#[cfg(test)]
pub(super) fn decisions_for_test(steps: &[Value]) -> Vec<Value> {
    decisions(steps)
}

#[cfg(test)]
pub(super) fn created_for_test(steps: &[Value]) -> Vec<Value> {
    created(steps)
}
