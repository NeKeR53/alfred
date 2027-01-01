//! Lancer un script dans le cadre invisible, et rendre son résultat.

#[cfg(test)]
use std::sync::Mutex;
use crate::kernel::app_db::AgentScope;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;
use crate::skills::api::Workshop;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use super::execution::{MAX_DURATION, Registered, Who, frame_key};
use super::output::{failure, shape};
use tokio::time::Instant;

/// Attente maximale de ce départ (AP-148) : la page annonce le script quand elle l’a chargé.
const START_LIMIT: Duration = Duration::from_secs(120);

/// Attente maximale d’une exécution, accords compris : au-delà, le cadre s’arrête de lui-même.
const MAX_WAIT: Duration = Duration::from_secs(15 * 60);

/// Exécute `code` pour la conversation : `{ result, logs, calls, ms }`, et les appels faits.
pub async fn execute(state: &Arc<AppState>, conversation: &str, code: &str, input: Value, examples: bool) -> (AppResult<Value>, Vec<String>) {
    let who = Who::of(state, conversation);
    match execute_inner(state, who, code, input, examples).await {
        Ok((answer, calls, ms)) => (answer.and_then(|answer| shape(answer, &calls, ms)), calls),
        Err(error) => (Err(error), Vec::new()),
    }
}

/// Exécute le script gardé d’un agent dans un passage d’automatisation (AP-97), avec les droits de cet agent et rien de
/// plus : sa fiche, ses skills, ses dossiers. `scope` : celui du passage, où personne ne répond à une carte. `thread` :
/// la conversation au nom de laquelle partent ses commandes `alfred`. Rend la sortie du script, entière, et les appels
/// faits, même après un échec.
pub async fn execute_for_agent(state: &Arc<AppState>, agent: &str, scope: AgentScope, thread: &str, code: &str, input: Value) -> (AppResult<Value>, Vec<String>) {
    let who = Who {
        conversation: scope.module.clone(),
        owner: Some(agent.to_string()),
        scope: None,
        thread: thread.to_string(),
        passage: Some(scope).filter(crate::kernel::conversation_scope::plain_passage),
        parent: None,
    };
    match execute_inner(state, who, code, input, false).await {
        Ok((answer, calls, _)) => (answer.and_then(|answer| failure(&answer, &calls).map_or_else(|| Ok(answer["output"].clone()), Err)), calls),
        Err(error) => (Err(error), Vec::new()),
    }
}

fn allowed_time(_run: &str) -> Duration {
    #[cfg(test)]
    if TEST_SHORT.lock().is_ok_and(|short| short.iter().any(|known| known == _run)) {
        return Duration::from_millis(500);
    }
    MAX_DURATION
}

/// Exécutions à la durée écourtée dans les tests.
#[cfg(test)]
pub static TEST_SHORT: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Réponse brute du cadre, appels faits et durée.
type Ran = (AppResult<Value>, Vec<String>, u64);

async fn execute_inner(state: &Arc<AppState>, who: Who, code: &str, input: Value, examples: bool) -> AppResult<Ran> {
    let js = wrap(state, code)?;
    let id = uuid::Uuid::new_v4().simple().to_string();
    let conversation = who.conversation.clone();
    let owner = who.owner.clone();
    let run = who.run(js, allowed_time(&conversation), examples);
    // Seul, il a d’abord le temps de partir ; lancé par un script, il garde l’échéance de celui-ci.
    if run.parent.is_none() {
        run.set_deadline(Instant::now() + START_LIMIT);
    }
    let mut registered = Registered::new(state, &id, run.clone())?;
    let started = Instant::now();
    // Le cadre attend sans limite propre : le cœur l’arrête à l’échéance, repoussée pendant l’attente d’un accord.
    let ask = state.ask_ui(
        "agent:code",
        json!({ "run": id, "key": frame_key(state), "input": input, "timeoutMs": MAX_WAIT.as_millis() as u64 }),
        MAX_WAIT,
    );
    tokio::pin!(ask);
    let answer = tokio::select! {
        answer = &mut ask => {
            registered.answered = true;
            answer
        }
        () = run.deadline.passed() => Err(run.expired()),
    };
    drop(registered);
    let ms = started.elapsed().as_millis() as u64;
    let calls = run.calls.lock().map(|calls| calls.clone()).unwrap_or_default();
    let failed = match &answer {
        Ok(answer) => failure(answer, &calls),
        Err(error) => Some(AppError::new(error.message.clone())),
    };
    let summary = match &failed {
        None => format!("Code Mode : {} appel(s) en {ms} ms", calls.len()),
        Some(error) => format!("Code Mode, échec : {}", error.message),
    };
    crate::skills::notices::journal(
        state,
        "agent",
        "alfred run",
        failed.is_none(),
        Some(ms),
        &summary,
        Some(&match owner {
            Some(owner) => json!({ "agent": owner, "run": conversation, "calls": calls }),
            None => json!({ "conversation": conversation, "calls": calls }),
        }),
    );
    Ok((answer, calls, ms))
}

/// Le code de l’agent devient le corps d’une fonction asynchrone `(api, input)`.
pub(super) fn wrap(state: &AppState, code: &str) -> AppResult<String> {
    if code.lines().any(|line| {
        let line = line.trim_start();
        line.starts_with("import ") || line.starts_with("import{") || line.starts_with("export ")
    }) {
        return Err(AppError::new(
            "Pas d’import ni d’export dans `alfred run` : le code est le corps d’une fonction. Appelle les fonctions par `api.module.fonction(entrée)`.",
        ));
    }
    let source = format!("export default async function (api, input) {{\n{code}\n}}\n");
    state.port::<dyn Workshop>().compile(&source, "alfred-run.ts").map_err(|diagnostics| {
        // Les lignes comptent depuis le code de l’agent, sans la ligne ajoutée.
        let shifted: Vec<Value> = diagnostics
            .iter()
            .map(|diagnostic| json!({ "message": diagnostic.message, "line": diagnostic.line.map(|line| line.saturating_sub(1)), "column": diagnostic.column }))
            .collect();
        AppError::with_detail("Le code ne se compile pas.", json!(shifted))
    })
}
