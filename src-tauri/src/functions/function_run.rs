//! Exécuter une fonction : par l’interface, en script ou dans le noyau Python du module.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use crate::functions::adapters;
use crate::functions::run_journal::{journal, keeps_quiet};
use crate::functions::scripts::{self, Runtime, ScriptCall};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space::valid_id;
use crate::kernel::state::AppState;
use crate::space::api::{FunctionDecl, ModuleManifest};

pub(super) fn split(reference: &str) -> AppResult<(&str, &str)> {
    reference
        .split_once('/')
        .filter(|(module, function)| valid_id(module) && valid_id(function))
        .ok_or_else(|| AppError::new(format!("Fonction désignée par « module/fonction » attendue : « {reference} ».")))
}

/// Exécute la fonction sans alimenter les états : le rafraîchissement d’un état fusionne lui-même la sortie.
pub async fn call_unfed(state: &Arc<AppState>, reference: &str, input: Value, caller: &str, examples: bool) -> AppResult<Value> {
    let (module, function) = split(reference)?;
    let space = state.space()?;
    let manifest = space.module(module)?;
    let Some(declared) = manifest.functions.iter().find(|declared| declared.id == function) else {
        return Err(AppError::new(format!("La fonction « {reference} » n’est pas déclarée dans son module.")));
    };
    state.port::<dyn crate::functions::api::Runnable>().ensure_runnable(state, reference, caller)?;
    let answered = state.port::<dyn crate::functions::api::Examples>();
    let examples = examples || answered.examples_on(state, module);
    if examples && declared.is_connector() {
        let answers: Vec<_> = declared
            .examples
            .iter()
            .map(|example| crate::functions::api::Example { name: &example.name, input: &example.input, output: &example.output })
            .collect();
        answered.answer_from_examples(state, reference, &answers, &input, caller)
    } else if declared.runtime.is_script() {
        call_script(state, &space, &manifest, declared, input, caller, examples).await
    } else {
        let mut payload = json!({ "function": reference, "input": input, "caller": caller });
        if examples {
            payload["examples"] = json!(true);
        }
        // La coquille exécute la fonction sans alimenter les états : c’est fait par le cœur, une seule fois.
        payload["fed"] = json!(true);
        if keeps_quiet() {
            payload["quiet"] = json!(true);
        }
        let Some(pass) = crate::kernel::listening_pass::current() else {
            return state.ask_ui("function:call", payload, Duration::from_secs(180)).await;
        };
        // Une écoute (A-35) : un cadre à elle, que la coquille ferme si le passage est coupé.
        payload["passage"] = json!(pass.id());
        let asked = Asked { state, passage: pass.id().to_string(), answered: false };
        let result = state.ask_ui("function:call", payload, Duration::from_secs(180)).await;
        asked.answer(result)
    }
}

/// Appel d’une fonction TypeScript par une écoute : abandonné sans réponse, son cadre se ferme et la fonction s’arrête.
struct Asked<'a> {
    state: &'a AppState,
    passage: String,
    answered: bool,
}

impl Asked<'_> {
    fn answer(mut self, result: AppResult<Value>) -> AppResult<Value> {
        self.answered = true;
        result
    }
}

impl Drop for Asked<'_> {
    fn drop(&mut self) {
        if !self.answered {
            self.state.emit("function:cancel", json!({ "passage": self.passage }));
        }
    }
}

/// Fonction d’un skill : son script prend les arguments d’une ligne de commande.
fn takes_args(manifest: &ModuleManifest, function: &str) -> bool {
    manifest.skill_link.as_ref().is_some_and(|link| link.takes_args(function))
}

/// Script d’une fonction venue du skill du module.
fn function_file(manifest: &ModuleManifest, function: &str) -> Option<std::path::PathBuf> {
    manifest.skill_link.as_ref().and_then(|link| link.function_file(function))
}

/// Dossier courant d’une fonction : celui du skill pour une fonction du skill, sinon celui du module.
fn function_dir(space: &crate::kernel::space::Space, manifest: &ModuleManifest, function: &str) -> std::path::PathBuf {
    match manifest.skill_link.as_ref().and_then(|link| link.function_dir(function)) {
        Some(dir) => dir.to_path_buf(),
        None => space.module_dir(&manifest.id),
    }
}

/// Clés que l’appel nomme pour un script du skill du module (AP-132) : `{ args, stdin, secrets: { VARIABLE: "cle" } }`. Le module
/// lance la commande du skill, la clé va au script ; le module ne la reçoit pas. Une fonction du module lui-même n’en a pas.
async fn skill_keys_of(state: &Arc<AppState>, manifest: &ModuleManifest, declared: &FunctionDecl, mut input: Value) -> AppResult<(Value, crate::functions::api::Keys)> {
    if !takes_args(manifest, &declared.id) {
        return Ok((input, Default::default()));
    }
    let asked = input.as_object_mut().and_then(|fields| fields.remove("secrets"));
    let script_keys = state.port::<dyn crate::functions::api::ScriptKeys>();
    let wanted = script_keys.wanted(asked.as_ref())?;
    if wanted.is_empty() {
        return Ok((input, Default::default()));
    }
    let skill = manifest.skill_link.as_ref().map(|link| link.dir.clone()).unwrap_or_default();
    let home = crate::kernel::blocking::run(|| script_keys.home_of(state, &wanted, skill, &declared.id))?;
    let file = function_file(manifest, &declared.id).unwrap_or_default();
    if !adapters::host::leads_inside(&file, &home) {
        return Err(AppError::new(format!("« {} » mène hors du dossier du skill, par un lien : la clé ne part pas.", declared.id)));
    }
    Ok((input, script_keys.open(state, &wanted).await?))
}

/// Lance une fonction écrite en script, sans passer par l’interface, et note l’appel au journal.
async fn call_script(
    state: &Arc<AppState>,
    space: &crate::kernel::space::Space,
    manifest: &ModuleManifest,
    declared: &FunctionDecl,
    input: Value,
    caller: &str,
    examples: bool,
) -> AppResult<Value> {
    let reference = format!("{}/{}", manifest.id, declared.id);
    let started = std::time::Instant::now();
    if declared.runtime == Runtime::Python && declared.kernel {
        // Le noyau note lui-même au journal ses échecs et ce que le code écrit.
        let file = space.function_path(&manifest.id, declared);
        // Fonction d’un skill : le noyau du module, avec le dossier du skill comme dossier de travail.
        let skill_dir = function_file(manifest, &declared.id).map(|_| function_dir(space, manifest, &declared.id));
        let result = crate::functions::python::objects::run_function(state, &manifest.id, &file, skill_dir.as_deref(), input).await;
        let duration = Some(started.elapsed().as_millis() as u64);
        if result.is_ok() {
            journal(state, "function", &reference, true, duration, &format!("Appelée par {caller} (noyau Python)"), Some(&json!({ "caller": caller })));
        }
        return result;
    }
    let (input, keys) = skill_keys_of(state, manifest, declared, input).await?;
    // Pont du SDK : un jeton propre à cet appel, qui cesse de valoir à la fin du script ; `PYTHONPATH` donne
    // `import alfred` à une fonction Python.
    let bridge = crate::functions::python::bridge::env(state, &manifest.id, Some(&declared.id), examples)?;
    let mut env = vec![
        ("ALFRED_FUNCTION".to_string(), declared.id.clone()),
        ("ALFRED_CALLER".to_string(), caller.to_string()),
        ("ALFRED_SPACE".to_string(), space.root.to_string_lossy().to_string()),
    ];
    env.extend(bridge.env.iter().cloned());
    // Python : l’interpréteur de l’environnement du module, installé au premier appel s’il déclare des paquets.
    let interpreter = if declared.runtime == crate::functions::api::Runtime::Python {
        let (space, manifest) = (space.clone(), manifest.clone());
        match tokio::task::spawn_blocking(move || crate::functions::python::env::interpreter(&space, &manifest)).await {
            Ok(Ok(interpreter)) => Ok(Some(interpreter)),
            Ok(Err(error)) => Err(error),
            Err(_) => Err(AppError::new("La préparation de l’environnement Python a été interrompue.")),
        }
    } else {
        Ok(None)
    };
    let result = match interpreter {
        Err(error) => Err(error),
        Ok(interpreter) => {
            scripts::run(ScriptCall {
                runtime: declared.runtime,
                file: space.function_path(&manifest.id, declared),
                // Fonction d’un skill : le dossier du skill, où sont ses scripts et ses références.
                dir: function_dir(space, manifest, &declared.id),
                env,
                input,
                timeout: scripts::TIMEOUT,
                interpreter,
                command_line: takes_args(manifest, &declared.id),
                keys,
            })
            .await
        }
    };
    let result = match result {
        Err(error) if declared.runtime == Runtime::Python => Err(crate::functions::python::env::explain_failure(space, manifest, error).await),
        other => other,
    };
    // Ce que le script a écrit sur stderr part au journal : sans son jeton.
    let result = result.map_err(|error| crate::functions::python::bridge::redact_error(error, bridge.token()));
    drop(bridge);
    let duration = Some(started.elapsed().as_millis() as u64);
    match &result {
        Ok(_) => journal(state, "function", &reference, true, duration, &format!("Appelée par {caller}"), Some(&json!({ "caller": caller }))),
        Err(error) => journal(
            state,
            "function",
            &reference,
            false,
            duration,
            &format!("Échec (appelée par {caller}) : {}", error.message),
            Some(&json!({ "caller": caller, "error": error.message, "diagnostics": error.detail })),
        ),
    }
    result
}
