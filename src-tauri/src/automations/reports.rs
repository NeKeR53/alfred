//! Les comptes rendus des passages (A-28) : écrits sans lancer de tour, lus par le responsable et l’utilisateur.

use super::adapters::supervision_store::reports_table;
use super::adapters::supervision_store::read_reports;
use super::adapters::supervision_store::prune_reports;
use super::adapters::supervision_store::one_report;
use super::adapters::supervision_store::add_report;
use crate::kernel::error::{AppResult, opt_arg};
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use serde_json::{Value, json};
use super::adapters::store::lock_db;
use super::definition::{Action, Automation, existing};
use super::owners::{owner_name, owner_of, trigger_owners};
use super::trace::Trace;

/// Comptes rendus gardés par automatisation.
const REPORTS_KEPT: i64 = 200;

/// Sortie d’une étape gardée dans un compte rendu, en caractères.
const STEP_OUTPUT_KEPT: usize = 600;

/// Champs d’une sortie de fonction qui disent ce qu’elle a créé (A-28) : un lien, une clé, un numéro.
const CREATED_LINKS: [&str; 5] = ["url", "link", "href", "webUrl", "htmlUrl"];

const CREATED_KEYS: [&str; 4] = ["key", "number", "ticket", "id"];

/// Compte rendu d’un passage, rangé chez son responsable.
#[derive(Debug, Clone)]
pub struct Report {
    pub id: i64,
    pub(super) owner: String,
    pub(super) value: Value,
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
        "at": crate::kernel::app_db::now(),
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
        let id = add_report(&db, &key, &automation.id, &owner, value["at"].as_str(), status, &value.to_string())?;
        prune_reports(&db, &key, &automation.id, REPORTS_KEPT)?;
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

/// Outil `automation_reports` : un agent à fiche lit les comptes rendus des automatisations dont il est responsable,
/// Alfred ceux de toutes. Rien n’est lancé.
pub fn reports_for_agent(state: &AppState, conversation: &str, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    let agent = state.port::<dyn crate::agents::api::Roster>().agent_of(state, conversation);
    let automation: Option<String> = opt_arg(args, "automation")?;
    let limit = opt_arg::<i64>(args, "limit")?.unwrap_or(10).clamp(1, 50);
    let owner = (agent != crate::agents::api::ALFRED).then_some(agent.as_str());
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
        Some(report) => one_report(&db, &key, id, report)?,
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

#[cfg(all(test, unix))]
pub(super) fn read_reports_for_test(db: &crate::kernel::Base, space: &str, automation: &str) -> Vec<Value> {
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
