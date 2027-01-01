//! Les commandes de l’interface : exécutions, scripts gardés, et le module qui les reçoit.

use std::sync::Arc;

use serde_json::{json, Value};

use super::{accept, home_module, keep, literals, load, parametrize, status_of, KeepOptions, ScriptParam, StoredRun, KEEP_DAYS, PERSONAL_MODULE};
use crate::kernel::error::{arg, AppError, AppResult};
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use crate::skills::adapters::kept_store as store;

/// Une exécution, pour la liste des Réglages : sans le code ni la sortie, lus à l’ouverture du détail.
pub(super) fn run_summary(run: &StoredRun) -> Value {
    json!({ "id": run.id, "at": run.at, "conversation": run.conversation, "ok": run.ok, "calls": run.calls, "ms": run.ms })
}

/// Modules où l’utilisateur peut garder un script : ceux qu’il peut modifier, et le module personnel.
pub(super) fn writable_modules(space: &Space) -> AppResult<Vec<Value>> {
    let mut modules: Vec<Value> = space
        .module_ids()
        .into_iter()
        .filter_map(|id| space.module(&id).ok())
        .filter(|manifest| !manifest.read_only() && manifest.id != PERSONAL_MODULE)
        .map(|manifest| json!({ "id": manifest.id, "name": manifest.name }))
        .collect();
    modules.push(json!({ "id": PERSONAL_MODULE, "name": "Mes scripts" }));
    Ok(modules)
}

/// Scripts gardés de l’espace ouvert : référence, état, description, entrée de leur premier test.
pub(super) fn kept_list(state: &AppState, space: &Space) -> AppResult<Vec<Value>> {
    let rows: Vec<(String, String, String)> = {
        let db = store::open(state)?;
        store::kept(&db, &space.key())?
    };
    let mut kept = Vec::new();
    for (reference, conversation, created_at) in rows {
        let Some((module, id)) = reference.split_once('/') else {
            continue;
        };
        // Une fonction retirée hors d’Alfred (fichier ou déclaration effacés) n’est plus listée.
        let Ok(manifest) = space.module(module) else {
            continue;
        };
        let Some(declared) = manifest.functions.iter().find(|declared| declared.id == id) else {
            continue;
        };
        kept.push(json!({
            "reference": reference,
            "module": module,
            "moduleName": manifest.name,
            "id": id,
            "description": declared.description,
            "effect": if declared.effect == Some(crate::space::api::Effect::Read) { "read" } else { "write" },
            "status": status_of(state, space, &reference).unwrap_or("toValidate"),
            "conversation": conversation,
            "createdAt": created_at,
            "input": declared.tests.first().map(|test| test.input.clone()).unwrap_or_else(|| json!({})),
        }));
    }
    Ok(kept)
}

/// Commandes de la coquille : `functions.acceptKept` (fiche du module) et `scripts.*` (Réglages → Scripts de
/// l’agent : exécutions gardées, détail, « Garder », scripts gardés, « Retirer »).
pub async fn handle(
    state: &Arc<AppState>,
    command: &str,
    args: &Value,
) -> Option<AppResult<Value>> {
    match command {
        "functions.acceptKept" => Some((|| {
            let reference: String = arg(args, "reference")?;
            accept(state, &state.space()?, &reference)?;
            Ok(json!({ "reference": reference, "status": "accepted" }))
        })()),
        "scripts.list" => Some(crate::kernel::blocking::run(|| {
            let space = state.space()?;
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(100)
                .min(500) as i64;
            let runs: Vec<StoredRun> = {
                let db = store::open(state)?;
                store::recent_runs(&db, &space.key(), limit)?
            };
            Ok(json!({
                "runs": runs.iter().map(run_summary).collect::<Vec<_>>(),
                "kept": kept_list(state, &space)?,
                "keepDays": KEEP_DAYS,
            }))
        })),
        "scripts.run" => Some((|| {
            let id: String = arg(args, "id")?;
            let run = load(state, &id)?;
            let mut value = run_summary(&run);
            value["literals"] = json!(literals(&run.code));
            value["code"] = json!(run.code);
            value["input"] = run.input.clone();
            value["output"] = run.output.clone();
            value["home"] = json!(home_module(&run.calls));
            value["modules"] = json!(writable_modules(&state.space()?)?);
            Ok(value)
        })()),
        "scripts.keep" => {
            let outcome = async {
                let id: String = arg(args, "id")?;
                let module: String = arg(args, "module")?;
                let name: String = arg(args, "name")?;
                let description: Option<String> = args
                    .get("description")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let mut run = load(state, &id)?;
                // Valeurs en dur choisies comme paramètres : `input.<id>` dans le code, la valeur devient le défaut.
                let mut params = Vec::new();
                let mut replacements = Vec::new();
                for chosen in args.get("params").and_then(Value::as_array).into_iter().flatten() {
                    let param: ScriptParam = serde_json::from_value(chosen.clone())
                        .map_err(|_| AppError::new("Paramètre illisible."))?;
                    let at = chosen["at"].as_u64().ok_or_else(|| AppError::new("Paramètre sans position."))?;
                    replacements.push((at as usize, param.id.clone()));
                    params.push(ScriptParam { example: Some(param.default.clone()), ..param });
                }
                run.code = parametrize(&run.code, &replacements)?;
                let conversation = run.conversation.clone();
                let options = KeepOptions { description, params, new: args.get("new").and_then(Value::as_bool).unwrap_or(false) };
                keep(state, &conversation, &format!("{module}/{name}"), options, &run, true).await
            }
            .await;
            Some(outcome)
        }
        "scripts.remove" => {
            let outcome = async {
                let reference: String = arg(args, "reference")?;
                let space = state.space()?;
                if status_of(state, &space, &reference).is_none() {
                    return Err(AppError::new("Cette fonction n’est pas un script gardé."));
                }
                state.port::<dyn crate::functions::api::Functions>().remove(state, &reference).await?;
                crate::kernel::blocking::run(|| -> AppResult<usize> {
                    store::remove_kept(&*store::open(state)?, &space.key(), &reference)
                })?;
                state.emit("space:changed", Value::Null);
                Ok(Value::Null)
            }
            .await;
            Some(outcome)
        }
        _ => None,
    }
}
