//! Les commandes `alfred api`, `call`, `run` et `runs`.

use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;
use crate::skills::adapters::{script_files, skill_dirs};
use crate::skills::api::AgentDesk;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use super::arguments::{options, options_with};
use super::calls::{call_once, resolve};
use super::catalog::api;
use super::launch::execute;
use super::output::MAX_OUTPUT;

pub async fn handle(
    state: &Arc<AppState>,
    conversation: &str,
    command: &str,
    argv: &[String],
    stdin: Option<&str>,
    cwd: Option<&Path>,
) -> Option<AppResult<Value>> {
    match command {
        "api" => Some(api(state, conversation, argv)),
        "call" => Some(call_command(state, conversation, argv, stdin, cwd).await),
        "run" => Some(run_command(state, conversation, argv, stdin, cwd).await),
        "runs" => Some(options(argv, &["limit"]).and_then(|(_, named)| {
            let limit = named.get("limit").and_then(Value::as_str).and_then(|raw| raw.parse().ok()).unwrap_or(20usize);
            crate::skills::kept_scripts::list(state, limit.clamp(1, 200))
        })),
        _ => None,
    }
}

/// `alfred call module/fonction --champ valeur` : une fonction, ses champs en options, sans code à citer.
async fn call_command(state: &Arc<AppState>, conversation: &str, argv: &[String], stdin: Option<&str>, cwd: Option<&Path>) -> AppResult<Value> {
    let target = argv.first().filter(|value| value.contains('/') && !value.starts_with("--")).ok_or_else(|| {
        AppError::new("Donne la fonction : `alfred call module/fonction --champ valeur`. `alfred api` les liste.")
    })?;
    let scope = crate::kernel::conversation_scope::tool_scope(state, conversation);
    let snapshot = state.space()?.snapshot()?;
    let function = resolve(&snapshot.functions, &json!({ "function": target }))?;
    let schema = crate::kernel::conversation_scope::without_fixed_fields(scope.as_ref(), &function.reference, function.input.clone());
    let tool = json!({ "name": "call", "inputSchema": schema });
    let input = state.port::<dyn crate::kernel::contracts::app::AlfredCli>().parse_args(&tool, &argv[1..], stdin, cwd)?;
    let reference = function.reference.clone();
    let outcome = call_once(state, conversation, &reference, input).await;
    crate::skills::notices::journal(
        state,
        "agent",
        "alfred call",
        outcome.is_ok(),
        None,
        &format!("{reference} : {}", if outcome.is_ok() { "ok" } else { "échec" }),
        Some(&json!({ "conversation": conversation, "calls": [reference] })),
    );
    let mut value = outcome?;
    let text = serde_json::to_string(&value).unwrap_or_default();
    let size = text.chars().count();
    if size > MAX_OUTPUT {
        value = json!({
            "result": text.chars().take(MAX_OUTPUT / 2).collect::<String>(),
            "truncated": format!("Sortie de {size} caractères coupée (limite {MAX_OUTPUT}) : demande moins, ou filtre avec `alfred run`."),
        });
    }
    Ok(value)
}

/// Morceaux d’un objet donné à `--input`, jusqu’à son accolade.
fn cut_input(argv: &[String], first: &str) -> String {
    let start = argv.iter().position(|token| token == "--input").map_or(argv.len(), |at| at + 1);
    let mut whole = String::new();
    for token in argv.iter().skip(start) {
        if !whole.is_empty() {
            whole.push(' ');
        }
        whole.push_str(token);
        if token.ends_with('}') {
            return whole;
        }
    }
    first.to_string()
}

/// Source à exécuter : un fichier (relatif au dossier de l’agent) ou l’entrée standard.
fn source(state: &AppState, conversation: &str, positional: &[String], stdin: Option<&str>, cwd: Option<&Path>) -> AppResult<String> {
    match positional.first().map(String::as_str) {
        None | Some("-") => stdin
            .map(str::to_string)
            .filter(|code| !code.trim().is_empty())
            .ok_or_else(|| AppError::new("Donne le code : `alfred run fichier.ts`, ou `alfred run -` avec le code sur l’entrée standard.")),
        Some(file) => {
            let path = cwd.map(|cwd| cwd.join(file)).unwrap_or_else(|| Path::new(file).to_path_buf());
            // `alfred run scripts/a.ts` : le script du carnet de l’agent, d’où que parte la commande. Un chemin Windows
            // entier perd ses barres obliques inverses dans un shell `sh`.
            let named = file.replace('\\', "/");
            if !skill_dirs::has_file(&path) && named.trim_start_matches("./").starts_with("scripts/") {
                let space = state.space()?;
                let kept = state.port::<dyn AgentDesk>().script_file(state, &space, conversation, &named)?;
                return script_files::text(&kept).map_err(|error| AppError::new(format!("Lecture de {} impossible : {error}", kept.display())));
            }
            script_files::text(&path).map_err(|error| AppError::new(format!("Lecture de {} impossible : {error}", path.display())))
        }
    }
}

async fn run_command(
    state: &Arc<AppState>,
    conversation: &str,
    argv: &[String],
    stdin: Option<&str>,
    cwd: Option<&Path>,
) -> AppResult<Value> {
    let (positional, named) = options_with(argv, &["input", "again", "save", "description", "params"], &["examples", "new"])?;
    let text = |name: &str| named.get(name).and_then(Value::as_str).map(str::to_string);
    let input = match text("input") {
        Some(raw) => {
            // Sans ses guillemets, un objet arrive coupé à chaque espace, après le fichier : il se recolle.
            let rest = if raw.starts_with('{') && !raw.ends_with('}') { cut_input(argv, &raw) } else { raw };
            Some(state.port::<dyn crate::kernel::contracts::app::AlfredCli>().json_input(&rest, stdin, cwd)?)
        }
        None => None,
    };
    let (code, input) = match text("again") {
        Some(id) => {
            if positional.iter().any(|value| value != "-") {
                return Err(AppError::new("`--again` relance une exécution gardée : sans fichier."));
            }
            let stored = crate::skills::kept_scripts::load(state, &id)?;
            (stored.code, input.unwrap_or(stored.input))
        }
        None => (source(state, conversation, &positional, stdin, cwd)?, input.unwrap_or_else(|| json!({}))),
    };
    let examples = named.contains_key("examples");
    let started = std::time::Instant::now();
    let (outcome, calls) = execute(state, conversation, &code, input.clone(), examples).await;
    let ms = started.elapsed().as_millis() as u64;
    // Un code qui ne compile pas n’a pas tourné : il n’est pas gardé.
    let compiled = !matches!(&outcome, Err(error) if error.message == "Le code ne se compile pas.");
    let id = if compiled { Some(crate::skills::kept_scripts::record(state, conversation, &code, &input, &outcome, &calls, ms)?) } else { None };
    let mut shown = outcome?;
    shown["run"] = json!(id);
    if let (Some(target), Some(id)) = (text("save"), &id) {
        let stored = crate::skills::kept_scripts::load(state, id)?;
        let params = match text("params") {
            Some(raw) => serde_json::from_str(&raw).map_err(|_| {
                AppError::new("`--params` attend un tableau JSON : [{\"id\": \"equipe\", \"description\": \"Équipe suivie\", \"default\": \"Data\", \"example\": \"Ventes\"}].")
            })?,
            None => Vec::new(),
        };
        let options = crate::skills::kept_scripts::KeepOptions { description: text("description"), params, new: named.contains_key("new") };
        shown["saved"] = crate::skills::kept_scripts::save(state, conversation, &target, options, &stored).await?;
    }
    Ok(shown)
}
