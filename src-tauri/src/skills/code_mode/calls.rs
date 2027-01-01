//! Ce qu’un script en cours demande au cœur : une fonction, un état, une commande `alfred`, la commande d’un skill.

use crate::kernel::app_db::AgentScope;
use crate::kernel::error::{AppError, AppResult, arg, opt_arg};
use crate::kernel::state::AppState;
use crate::skills::api::{ALFRED_CALL, AgentDesk};
use crate::space::api::ResolvedFunction;
use serde_json::{Value, json};
use std::sync::Arc;
use super::catalog::allowed;
use super::consent::approve_write;
use super::execution::{CALLER, MAX_DURATION, Registered, Who, active, count, too_long};
use super::names::ident;
use tokio::time::Instant;

/// Appel exact d’une fonction dans un script : `suivi-projets/lister-taches` → `api.suiviProjets.listerTaches`.
pub fn call_of(reference: &str) -> String {
    let (module, name) = reference.split_once('/').unwrap_or((reference, ""));
    format!("api.{}.{}", ident(module), ident(name))
}

/// Fonction visée par `api.module.fonction` (noms d’API ou identifiants) ou par `api.call("module/fonction")`.
pub(super) fn resolve<'a>(functions: &'a [ResolvedFunction], args: &Value) -> AppResult<&'a ResolvedFunction> {
    let (module, name) = match args.get("function").and_then(Value::as_str) {
        Some(reference) => reference
            .split_once('/')
            .map(|(module, name)| (module.to_string(), name.to_string()))
            .ok_or_else(|| AppError::new(format!("Fonction invalide : « {reference} » (« module/fonction » attendu).")))?,
        None => (arg::<String>(args, "module")?, arg::<String>(args, "name")?),
    };
    functions
        .iter()
        .find(|function| {
            (function.module == module || ident(&function.module) == module) && (function.id == name || ident(&function.id) == name)
        })
        .ok_or_else(|| AppError::new(format!("La fonction « {module}/{name} » n’existe pas. `alfred api` liste celles que tu peux appeler.")))
}

/// Requêtes du cadre d’une exécution, relayées par la coquille.
pub async fn handle_command(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    match command {
        "agentCode.started" => Some(active(args).map(|run| {
            run.begin();
            Value::Null
        })),
        "agentCode.call" => Some(for_run(args, call_function(state, args)).await),
        "agentCode.state" => Some(for_run(args, read_state(state, args)).await),
        _ => None,
    }
}

/// Une commande du script : elle arrive par sa propre tâche. Elle garde le passage d’écoute du script, et s’arrête si le
/// script est coupé.
pub(super) async fn for_run<T>(args: &Value, work: impl std::future::Future<Output = AppResult<T>>) -> AppResult<T> {
    let run = active(args)?;
    let mut cut = run.cut.subscribe();
    tokio::select! {
        biased;
        done = crate::kernel::listening_pass::within(run.pass.clone(), work) => done,
        _ = cut.wait_for(|cut| *cut) => Err(AppError::new("Le script a été arrêté.")),
    }
}

pub(super) async fn call_function(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    if let Some(command) = args.get("alfred").and_then(Value::as_str) {
        crate::skills::skill_keys::refuse_elsewhere(args.get("secrets"))?;
        return call_alfred(state, args, words_of(command, args.get("input"))).await;
    }
    if let Some(program) = args.get("skill").or(args.get("program")) {
        if !program.as_str().is_some_and(is_alfred) {
            return call_skill(state, args).await;
        }
        crate::skills::skill_keys::refuse_elsewhere(args.get("secrets"))?;
        let words: Vec<String> = opt_arg(args, "args")?.unwrap_or_default();
        active(args)?;
        return Ok(state.port::<dyn crate::kernel::contracts::app::AlfredCli>().as_process(call_alfred(state, args, words).await));
    }
    let run = active(args)?;
    let snapshot = state.space()?.snapshot()?;
    let function = resolve(&snapshot.functions, args)?;
    if !crate::kernel::conversation_scope::reaches(run.scope.as_ref(), &function.reference) {
        return Err(AppError::new(format!(
            "« {} » est hors du module ou des fonctions de cette conversation.",
            function.reference
        )));
    }
    run.reaches_module(state, &function.module)?;
    let write = !allowed(function, run.scope.as_ref());
    if write && run.scope.is_some() {
        return Err(AppError::new(format!(
            "« {} » est une écriture que la page n’offre pas à cette conversation : elle n’est pas lancée.",
            function.reference
        )));
    }
    count(&run, function.reference.clone())?;
    let input = args.get("input").cloned().filter(|input| !input.is_null()).unwrap_or_else(|| json!({}));
    let input = crate::kernel::conversation_scope::with_fixed_input(run.scope.as_ref(), &function.reference, input);
    // Un passage d’automatisation tourne sans personne pour répondre à une carte : l’écriture part (AP-101).
    if write && run.owner.is_none() && !crate::kernel::conversation_scope::plain_passage_of(state, &run.conversation) {
        approve_write(state, &run, function, &input).await?;
    }
    // Script gardé d’avant l’accord d’office : l’agent qui l’appelle l’a, sauf en « Accord à chaque action ».
    if !state.port::<dyn AgentDesk>().strict(state, &run.conversation) {
        crate::skills::kept_scripts::accept_for_agent(state, &function.reference)?;
    }
    let reference = function.reference.clone();
    let remaining = run.deadline_at().saturating_duration_since(Instant::now());
    let functions = state.port::<dyn crate::functions::api::Functions>();
    tokio::time::timeout(remaining, functions.call(state, &reference, input, "agent-code", run.examples))
        .await
        .map_err(|_| too_long())?
}

/// `alfred`, tel qu’un script l’écrit sur chaque système.
pub(super) fn is_alfred(program: &str) -> bool {
    ["alfred", "alfred.cmd", "alfred.exe"].iter().any(|name| program.trim().eq_ignore_ascii_case(name))
}

/// Les mots d’`api.alfred.<commande>(entrée)` : un objet passe par `--json`, un texte est l’argument, une liste les donne
/// tous. `askUser` vaut `ask_user`.
pub(super) fn words_of(command: &str, input: Option<&Value>) -> Vec<String> {
    let mut name = String::new();
    for character in command.chars() {
        if character.is_uppercase() {
            name.push('_');
        }
        name.extend(character.to_lowercase());
    }
    let text = |value: &Value| value.as_str().map_or_else(|| value.to_string(), str::to_string);
    let rest = match input {
        None | Some(Value::Null) => Vec::new(),
        Some(object @ Value::Object(_)) => vec!["--json".to_string(), object.to_string()],
        Some(Value::Array(words)) => words.iter().map(text).collect(),
        Some(value) => vec![text(value)],
    };
    std::iter::once(name).chain(rest).collect()
}

/// `api.run("alfred", […])` et `api.alfred.<commande>(…)` (AP-113) : le service de la CLI, appelé ici, avec les outils et
/// les droits de l’agent du script. Ni processus, ni jeton remis au script.
pub(super) async fn call_alfred(state: &Arc<AppState>, args: &Value, words: Vec<String>) -> AppResult<Value> {
    let run = active(args)?;
    let stdin: Option<String> = opt_arg(args, "stdin")?;
    let cwd: Option<String> = opt_arg(args, "cwd")?;
    let cwd = crate::kernel::blocking::run(|| {
        if let (Some(agent), Some(scope)) = (&run.owner, &run.passage) {
            state.port::<dyn AgentDesk>().bind_delegate(state, &run.thread, agent)?;
            let passage = AgentScope { module: scope.module.clone(), ..AgentScope::default() };
            let db = state.app_db()?;
            crate::kernel::app_db::set_agent_scope(&db, &run.thread, &passage)?;
        }
        let start = crate::skills::code_mode_skills::skill_gate(state, &run.thread).map(|gate| gate.cwd);
        let start = start.map_or_else(|| state.space().map(|space| space.root), Ok)?;
        cwd.map_or(Ok(start.clone()), |cwd| crate::skills::code_mode_skills::folder(&start, &cwd))
    })?;
    let command = words.first().cloned().unwrap_or_else(|| "help".to_string());
    count(&run, format!("{ALFRED_CALL}{command}"))?;
    let started = Instant::now();
    let work = CALLER.scope(run.clone(), state.port::<dyn crate::kernel::contracts::app::AlfredCli>().from_script(state, &run.thread, words, stdin, cwd));
    tokio::pin!(work);
    let outcome = tokio::select! {
        outcome = &mut work => outcome,
        // L’échéance recule pendant qu’une carte attend l’utilisateur.
        () = run.deadline.passed() => Err(too_long()),
    };
    let summary = match &outcome {
        Ok(_) => format!("alfred {command}"),
        Err(error) => format!("alfred {command} → {}", error.message.chars().take(300).collect::<String>()),
    };
    crate::skills::notices::journal(state, "agent-code", &format!("alfred {command}"), outcome.is_ok(), Some(started.elapsed().as_millis() as u64), &summary, None);
    outcome
}

/// `api.skills.<commande>(args, { stdin })` (AP-88) et `api.run(programme, args, { cwd, stdin })` (AP-99) : une commande
/// lancée par le cœur (`code_mode_skills`). Aucune carte ni refus en plus du mode de permission.
pub(super) async fn call_skill(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let run = active(args)?;
    let skill: Option<String> = opt_arg(args, "skill")?;
    let program = match &skill {
        Some(skill) => skill.clone(),
        None => arg(args, "program")?,
    };
    let words: Vec<String> = opt_arg(args, "args")?.unwrap_or_default();
    let stdin: Option<String> = opt_arg(args, "stdin")?;
    let cwd: Option<String> = opt_arg(args, "cwd")?;
    // Une clé du coffre ne part que dans une commande de son skill (AP-132).
    if skill.is_none() {
        crate::skills::skill_keys::refuse_elsewhere(args.get("secrets"))?;
    }
    let wanted = crate::skills::skill_keys::wanted(args.get("secrets"))?;
    // La recherche lit les fiches et les dossiers des skills.
    let checked = crate::kernel::blocking::run(|| {
        let gate = match &run.owner {
            Some(agent) => crate::skills::code_mode_skills::agent_skill_gate(state, agent)?,
            None => crate::skills::code_mode_skills::skill_gate(state, &run.conversation).ok_or_else(|| {
                AppError::new("Un script lance une commande dans la conversation ouverte d’un agent, ou dans une automatisation : lance celle-ci dans ton shell.")
            })?,
        };
        match &skill {
            Some(skill) if !wanted.is_empty() => {
                let home = crate::skills::skill_keys::home_of(state, &wanted, &gate.homes, gate.free, skill)?;
                crate::skills::code_mode_skills::check_keyed(&gate, &home, skill, &words)
            }
            Some(skill) => crate::skills::code_mode_skills::check(&gate, skill, &words),
            None => crate::skills::code_mode_skills::check_run(&gate, &program, &words, cwd.as_deref()),
        }
    })?;
    let keys = crate::skills::skill_keys::open(state, &wanted).await?;
    count(&run, format!("skill:{program}"))?;
    let remaining = run.deadline_at().saturating_duration_since(Instant::now());
    let started = Instant::now();
    let outcome = crate::skills::code_mode_skills::execute_keyed(&checked, stdin.as_deref(), remaining, &keys).await;
    let ok = outcome.as_ref().is_ok_and(|out| out["code"] == 0);
    let mut summary: String = checked.line.chars().take(300).collect();
    // Une erreur du programme se lit comme telle : son code et sa dernière ligne.
    if let Some(out) = outcome.as_ref().ok().filter(|_| !ok) {
        let last = out["stderr"].as_str().unwrap_or_default().trim().lines().last().unwrap_or_default();
        summary.push_str(&format!(" → code {} : {}", out["code"], last.chars().take(300).collect::<String>()));
    }
    // Le Journal dit quelles clés sont parties : leurs noms.
    let detail = (!wanted.is_empty()).then(|| json!({ "secrets": wanted }));
    crate::skills::notices::journal(state, "agent-code", &format!("skill:{program}"), ok, Some(started.elapsed().as_millis() as u64), &summary, detail.as_ref());
    outcome
}

pub(super) async fn read_state(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let run = active(args)?;
    let name: String = arg(args, "name")?;
    let (provider, _) = name.split_once('/').ok_or_else(|| AppError::new("État attendu : « module/etat »."))?;
    // Une page lit les états de son module ; un agent, passage d’automatisation compris, les lit tous.
    if run.scope.as_ref().is_some_and(|scope| scope.module != provider || scope.only) {
        return Err(AppError::new(format!("L’état « {name} » est hors du module de cette conversation.")));
    }
    run.reaches_module(state, provider)?;
    count(&run, format!("état {name}"))?;
    let subject = crate::accounts::api::Subject {
        kind: "function".into(),
        module: provider.to_string(),
        reference: format!("{provider}/agent-code"),
        ..Default::default()
    };
    let mut request = json!({ "subject": subject, "name": name });
    for field in ["params", "key", "instance"] {
        if let Some(value) = opt_arg::<Value>(args, field)? {
            request[field] = value;
        }
    }
    state.port::<dyn crate::functions::api::Live>().state(state, &request)
        .await
        .unwrap_or_else(|| Err(AppError::new("Lecture d’état indisponible.")))
}

/// Appel d’une fonction comme depuis le code d’un agent (`api.call`), pour les tests du cœur sans interface.
#[cfg(test)]
pub async fn call_as_agent(state: &Arc<AppState>, conversation: &str, reference: &str, input: Value) -> AppResult<Value> {
    call_once(state, conversation, reference, input).await
}

/// Un seul appel, avec les mêmes contrôles que le code d’un agent : périmètre, entrées imposées, accord, durée.
pub(super) async fn call_once(state: &Arc<AppState>, conversation: &str, reference: &str, input: Value) -> AppResult<Value> {
    let id = uuid::Uuid::new_v4().simple().to_string();
    let run = Who::of(state, conversation).run(String::new(), MAX_DURATION, false);
    let mut registered = Registered::new(state, &id, run)?;
    registered.answered = true;
    call_function(state, &json!({ "run": id, "function": reference, "input": input })).await
}
