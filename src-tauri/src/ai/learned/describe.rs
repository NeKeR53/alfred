//! Lister les décisions apprises, pour les agents, les pages et les Réglages.

use serde_json::{json, Value};

use super::definition::Definition;
use super::memory::{store, trained};
use super::registry::definitions;
use super::store::{self, Measures};
use super::{calibrate, model};
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

fn measures_json(measures: &Measures) -> Value {
    let rate = |hits: u64, total: u64| (total > 0).then(|| (hits as f64 / total as f64 * 1000.0).round() / 1000.0);
    json!({
        "compared": measures.compared,
        "agreement": rate(measures.agreed, measures.compared),
        "shadowCompared": measures.shadow_compared,
        "shadowAgreement": rate(measures.shadow_agreed, measures.shadow_compared),
        "routed": measures.routed,
        "corrected": measures.corrected,
        "reads": measures.reads,
        "readMsAverage": (measures.reads > 0).then(|| measures.read_ms / measures.reads),
        "sure": measures.sure,
        "unsure": measures.unsure,
        "slow": measures.slow,
        "cold": measures.cold,
        "failed": measures.failed,
    })
}

/// Une décision, pour les agents et les pages : question, choix, exemples, état de la calibration et mesures.
pub fn describe(state: &AppState, definition: &Definition) -> AppResult<Value> {
    let store = store(state, &definition.id)?;
    let all = store::current(&store.examples()?);
    let labels = definition.labels();
    let examples = all.iter().filter(|example| labels.contains(&example.label)).count();
    let trained = trained(state, &definition.id)?;
    let min_examples = calibrate::min_rows(labels.len());
    let status = if model::installed(state).is_none() {
        "model-missing"
    } else {
        match trained.as_deref() {
            Some(trained) if trained.asked.labels != labels => "relearning",
            Some(trained) if trained.report.served && !trained.report.shadow => "ready",
            Some(trained) if !trained.report.shadow && trained.head.is_some() => "learning",
            _ if examples < min_examples => "shadow",
            _ => "learning",
        }
    };
    let calibration = trained.as_ref().and_then(|trained| trained.calibration.as_ref()).map(|calibration| {
        let mut shown = json!({
            "examples": calibration.examples,
            "temperature": calibration.temperature,
            "qhat": calibration.qhat,
        });
        // La ligne décide (AP-127). La bande ne vaut que sans elle : une calibration d’avant.
        match calibration.line {
            Some(line) => shown["line"] = json!(line),
            None => {
                shown["bandReachable"] = json!(calibration.band.reachable);
                shown["threshold"] = json!(calibration.band.threshold);
            }
        }
        shown
    });
    Ok(json!({
        "id": definition.id,
        "owner": definition.owner,
        "question": definition.title,
        "choices": definition.choices.iter().map(|(id, name, _)| json!({ "id": id, "name": name })).collect::<Vec<_>>(),
        "examples": examples,
        "setAside": all.len() - examples,
        "minExamples": min_examples,
        "status": status,
        "crossValidation": trained.as_ref().and_then(|trained| trained.report.cv),
        "engineAccuracy": trained.as_ref().and_then(|trained| trained.report.engine_accuracy),
        "calibration": calibration,
        "measures": measures_json(&store.measures()),
    }))
}

pub fn list(state: &AppState) -> AppResult<Value> {
    let decisions: Vec<Value> = definitions(state)?.iter().map(|definition| describe(state, definition)).collect::<AppResult<_>>()?;
    Ok(json!({ "decisions": decisions, "model": model::status(state) }))
}
