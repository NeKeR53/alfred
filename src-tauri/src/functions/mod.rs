//! Fonctions de l’espace : des modules partagés, déclarés dans le manifeste de leur module, que les pages, les
//! agents, les webhooks et la planification appellent de la même façon. Elles s’exécutent dans un cadre invisible de
//! la coquille, avec le même pont que les pages : Rust transmet l’appel et attend le résultat.

pub(crate) mod channels;
pub(crate) mod commands;
pub(crate) mod file_text;
pub(crate) mod file_text_store;
pub(crate) mod function_results;
pub(crate) mod jobs;
pub(crate) mod jobs_store;
pub(crate) mod module_cli;
pub(crate) mod module_documents;
pub(crate) mod module_events;
pub(crate) mod module_events_store;
pub(crate) mod module_files;
pub(crate) mod module_history;
pub(crate) mod module_search;
pub(crate) mod module_semantic;
pub(crate) mod module_semantic_store;
pub(crate) mod python;
pub(crate) mod schedules;
pub(crate) mod schedules_store;
pub(crate) mod script_sdk;
pub(crate) mod scripts;
pub(crate) mod state_refresh;
pub(crate) mod states;
pub(crate) mod states_disk;
pub(crate) mod team_sync;
pub(crate) mod team_sync_store;
pub(crate) mod webhooks;
pub(crate) mod webhooks_store;

pub mod api;
pub mod provide;

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use crate::kernel::app_db::{self, JournalEntry};
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::accounts::api::Subject;
use crate::functions::scripts::{Runtime, ScriptCall};
use crate::kernel::space::valid_id;
use crate::space::api::{FunctionDecl, ModuleManifest, Uses};
use crate::kernel::state::AppState;

#[track_caller]

fn db(state: &AppState) -> AppResult<crate::kernel::held::Guard<'_, rusqlite::Connection>> {
    state.app_db()
}

fn split(reference: &str) -> AppResult<(&str, &str)> {
    reference
        .split_once('/')
        .filter(|(module, function)| valid_id(module) && valid_id(function))
        .ok_or_else(|| AppError::new(format!("Fonction désignée par « module/fonction » attendue : « {reference} ».")))
}

/// Appelle une fonction depuis Rust (agent, webhook, planification) : l’interface l’exécute et renvoie sa sortie.
/// Le module de la fonction réglé en mode « données d’exemple », l’appel en suit le mode.
pub async fn call(state: &Arc<AppState>, reference: &str, input: Value, caller: &str) -> AppResult<Value> {
    call_in(state, reference, input, caller, false).await
}

/// Comme `call` ; `examples` : l’appelant montre des données d’exemple, et l’appel aussi, quel que soit le réglage
/// du module appelé (une dépendance suit le mode du module qui l’appelle). Une fonction de connecteur rend alors
/// son exemple sans être lancée ; une autre s’exécute, et ce qu’elle appelle reste en mode exemple.
pub async fn call_in(state: &Arc<AppState>, reference: &str, input: Value, caller: &str, examples: bool) -> AppResult<Value> {
    let fed_input = input.clone();
    let result = call_unfed(state, reference, input, caller, examples).await;
    let space = state.space()?;
    let examples = examples || split(reference).is_ok_and(|(module, _)| state.port::<dyn crate::studio::api::Trials>().examples_on(state, module));
    // La sortie d’une lecture alimente l’état qu’elle déclare (`states.rs`), quel que soit l’appelant.
    if let Ok(output) = &result {
        if let Err(error) = crate::functions::states::feed(state, &space, reference, &fed_input, None, examples, output) {
            log::error!("état alimenté par {reference} : {}", error.message);
        }
    }
    // Une écriture (sans objet rendu) : le fournisseur rafraîchit ses états suivis.
    if let Ok((module, function)) = split(reference) {
        let write = space.module(module).ok().and_then(|manifest| {
            manifest.functions.iter().find(|declared| declared.id == function).map(|declared| {
                declared.effect != Some(crate::space::api::Effect::Read) && declared.entity.is_none()
            })
        });
        if write == Some(true) {
            crate::functions::state_refresh::module_written(state, module, Some(function));
        }
    }
    result
}

/// Exécute la fonction sans alimenter les états : le rafraîchissement d’un état fusionne lui-même la sortie.
pub async fn call_unfed(state: &Arc<AppState>, reference: &str, input: Value, caller: &str, examples: bool) -> AppResult<Value> {
    let (module, function) = split(reference)?;
    let space = state.space()?;
    let manifest = space.module(module)?;
    let Some(declared) = manifest.functions.iter().find(|declared| declared.id == function) else {
        return Err(AppError::new(format!("La fonction « {reference} » n’est pas déclarée dans son module.")));
    };
    state.port::<dyn crate::skills::api::CodeMode>().ensure_runnable(state, reference, caller)?;
    let trials = state.port::<dyn crate::studio::api::Trials>();
    let examples = examples || trials.examples_on(state, module);
    if examples && declared.is_connector() {
        let answers: Vec<_> = declared
            .examples
            .iter()
            .map(|example| crate::studio::api::Example { name: &example.name, input: &example.input, output: &example.output })
            .collect();
        trials.answer_from_examples(state, reference, &answers, &input, caller)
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

/// Une fonction `draft` est une écriture (AP-31) : la règle dite par `declare_function` et par `check`.
pub fn draft_needs_write() -> AppError {
    AppError::new("`draft: true` va avec `effect: \"write\"` : un brouillon est une écriture chez le service. Déclare `effect: \"write\"`, ou retire `draft`.")
}

fn declaration_for(manifest: &ModuleManifest, id: &str) -> AppResult<FunctionDecl> {
    manifest.functions.iter().find(|declared| declared.id == id).cloned().ok_or_else(|| AppError::new("Fonction inconnue."))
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
async fn skill_keys_of(state: &Arc<AppState>, manifest: &ModuleManifest, declared: &FunctionDecl, mut input: Value) -> AppResult<(Value, crate::skills::api::Keys)> {
    if !takes_args(manifest, &declared.id) {
        return Ok((input, Default::default()));
    }
    let asked = input.as_object_mut().and_then(|fields| fields.remove("secrets"));
    let skill_keys = state.port::<dyn crate::skills::api::SkillKeys>();
    let wanted = skill_keys.wanted(asked.as_ref())?;
    if wanted.is_empty() {
        return Ok((input, Default::default()));
    }
    let skill = manifest.skill_link.as_ref().map(|link| link.dir.clone()).unwrap_or_default();
    let home = crate::kernel::blocking::run(|| skill_keys.home_of(state, &wanted, &[skill], false, &declared.id))?;
    let file = function_file(manifest, &declared.id).unwrap_or_default();
    if !crate::platform::programs::real(&file).starts_with(crate::platform::programs::real(&home)) {
        return Err(AppError::new(format!("« {} » mène hors du dossier du skill, par un lien : la clé ne part pas.", declared.id)));
    }
    Ok((input, skill_keys.open(state, &wanted).await?))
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

tokio::task_local! {
    static WITHOUT_SUCCESS: ();
}

fn keeps_quiet() -> bool {
    WITHOUT_SUCCESS.try_with(|_| ()).is_ok()
}

/// Mène `work` ; avec `quiet`, une réussite ne s’écrit pas au Journal, un échec toujours (`schedules.rs`).
pub async fn without_success<F: std::future::Future>(quiet: bool, work: F) -> F::Output {
    if quiet { WITHOUT_SUCCESS.scope((), work).await } else { work.await }
}

/// Écrit une ligne au journal d’exécution de l’espace ouvert.
pub fn journal(
    state: &AppState,
    kind: &str,
    subject: &str,
    ok: bool,
    duration_ms: Option<u64>,
    summary: &str,
    detail: Option<&Value>,
) {
    if ok && keeps_quiet() {
        return;
    }
    let Ok(space) = state.space().map(|space| space.key()) else { return };
    let entry = JournalEntry { space: &space, kind, subject, status: if ok { "ok" } else { "error" }, duration_ms, summary, detail };
    // Un passage d’écoute ne s’écrit que s’il a agi ou échoué (A-35).
    if crate::kernel::listening_pass::hold(&entry) {
        return;
    }
    if let Ok(db) = db(state) {
        let _ = app_db::record_journal(&db, &entry);
    }
    state.emit("journal:changed", Value::Null);
}

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    Some(match command {
        "functions.declare" => (|| {
            let space = state.space()?;
            let module: String = arg(args, "module")?;
            let id: String = arg(args, "id")?;
            if !valid_id(&id) {
                return Err(AppError::new(
                    "Identifiant de fonction invalide : minuscules, chiffres et tirets uniquement.",
                ));
            }
            let mut manifest = space.module(&module)?;
            if manifest.read_only() {
                return Err(AppError::new(crate::space::api::imported_refusal(&manifest)));
            }
            let declaration = FunctionDecl {
                id: id.clone(),
                description: opt_arg::<String>(args, "description")?.unwrap_or_default(),
                input: args.get("input").cloned().unwrap_or_else(|| json!({ "type": "object" })),
                output: args.get("output").cloned().unwrap_or(Value::Null),
                tool: opt_arg::<bool>(args, "tool")?.unwrap_or(false),
                uses: opt_arg::<Uses>(args, "uses")?.unwrap_or_default(),
                runtime: opt_arg::<Runtime>(args, "runtime")
                    .map_err(|_| AppError::new("Langage inconnu : `runtime` vaut ts, bash, pwsh ou python."))?
                    .unwrap_or_default(),
                kernel: opt_arg::<bool>(args, "kernel")?.unwrap_or(false),
                effect: opt_arg::<crate::space::api::Effect>(args, "effect")
                    .map_err(|_| AppError::new("Effet inconnu : `effect` vaut read ou write."))?,
                draft: opt_arg::<bool>(args, "draft")?.unwrap_or(false),
                // État ou entité que la sortie alimente (`states.rs`), et champ de l’entrée qui porte la sous-clé.
                state: opt_arg::<String>(args, "state")?.filter(|value| !value.is_empty()),
                entity: opt_arg::<String>(args, "entity")?.filter(|value| !value.is_empty()),
                param: opt_arg::<String>(args, "param")?.filter(|value| !value.is_empty()),
                touches: opt_arg::<Vec<String>>(args, "touches")?,
                tests: opt_arg::<Vec<crate::space::api::FunctionTest>>(args, "tests")
                    .map_err(|error| AppError::new(format!("Tests illisibles : {}", error.message)))?
                    .unwrap_or_default(),
                examples: opt_arg::<Vec<crate::space::api::FunctionExample>>(args, "examples")
                    .map_err(|error| AppError::new(format!("Exemples illisibles : {}", error.message)))?
                    .unwrap_or_default(),
            };
            let mut declaration = declaration;
            let refuse_draft = |declared: &FunctionDecl| {
                if declared.draft && !declared.makes_draft() {
                    return Err(draft_needs_write());
                }
                Ok(())
            };
            match manifest.functions.iter_mut().find(|declared| declared.id == id) {
                Some(existing) => {
                    // Une redéclaration qui ne parle pas de l’effet, des tests ou des exemples les garde.
                    if args.get("effect").is_none() {
                        declaration.effect = existing.effect;
                    }
                    if args.get("draft").is_none() {
                        declaration.draft = existing.draft && declaration.effect == Some(crate::space::api::Effect::Write);
                    }
                    if args.get("tests").is_none() {
                        declaration.tests = std::mem::take(&mut existing.tests);
                    }
                    if args.get("examples").is_none() {
                        declaration.examples = std::mem::take(&mut existing.examples);
                    }
                    if args.get("touches").is_none() {
                        declaration.touches = existing.touches.take();
                    }
                    for (field, kept, declared) in [
                        ("state", &mut existing.state, &mut declaration.state),
                        ("entity", &mut existing.entity, &mut declaration.entity),
                        ("param", &mut existing.param, &mut declaration.param),
                    ] {
                        if args.get(field).is_none() {
                            *declared = kept.take();
                        }
                    }
                    refuse_draft(&declaration)?;
                    *existing = declaration
                }
                None => {
                    refuse_draft(&declaration)?;
                    manifest.functions.push(declaration)
                }
            }
            space.write_module(&manifest)?;
            let file = space.function_path(&module, &declaration_for(&manifest, &id)?);
            if let Some(parent) = file.parent() {
                std::fs::create_dir_all(parent)?;
            }
            state.emit("space:changed", Value::Null);
            Ok(json!({ "reference": format!("{module}/{id}"), "file": file.to_string_lossy() }))
        })(),
        "functions.remove" => (|| {
            let space = state.space()?;
            let reference: String = arg(args, "reference")?;
            let (module, function) = split(&reference)?;
            let mut manifest = space.module(module)?;
            if manifest.read_only() {
                return Err(AppError::new("Ce module est en lecture seule."));
            }
            let file = space.function_file(module, function);
            manifest.functions.retain(|declared| declared.id != function);
            space.write_module(&manifest)?;
            // Le manifeste ne la déclare plus : un fichier qui reste est seulement noté.
            if let Err(error) = std::fs::remove_file(&file) {
                if error.kind() != std::io::ErrorKind::NotFound {
                    log::warn!("fichier de la fonction {reference} non supprimé ({}) : {error}", file.display());
                }
            }
            state.port::<dyn crate::accounts::api::Consents>().forget_function(state, &reference)?;
            state.emit("space:changed", Value::Null);
            Ok(Value::Null)
        })(),
        "functions.setTool" => (|| {
            let space = state.space()?;
            let reference: String = arg(args, "reference")?;
            let tool: bool = arg(args, "tool")?;
            let (module, function) = split(&reference)?;
            let mut manifest = space.module(module)?;
            if manifest.read_only() {
                return Err(AppError::new("Ce module est en lecture seule : la fonction garde son réglage d’origine."));
            }
            let declared = manifest
                .functions
                .iter_mut()
                .find(|declared| declared.id == function)
                .ok_or_else(|| AppError::new("Fonction inconnue."))?;
            declared.tool = tool;
            space.write_module(&manifest)?;
            state.emit("space:changed", Value::Null);
            Ok(Value::Null)
        })(),
        "functions.call" => {
            let reference: Result<String, _> = arg(args, "function");
            match reference {
                Ok(reference) => {
                    let caller = opt_arg::<String>(args, "caller").ok().flatten();
                    let caller = caller.as_deref().unwrap_or("interface");
                    // La coquille dit si l’appelant montre des données d’exemple (un cadre ne l’atteint pas).
                    let examples = opt_arg::<bool>(args, "examples").ok().flatten().unwrap_or(false);
                    call_in(state, &reference, args.get("input").cloned().unwrap_or(json!({})), caller, examples).await
                }
                Err(error) => Err(error),
            }
        }
        // Une page ou une fonction d’un autre module demande à appeler cette fonction : l’utilisateur l’accorde.
        "frame.functions.authorize" => {
            let parsed: AppResult<(Subject, String)> =
                (|| Ok((arg(args, "subject")?, arg::<String>(args, "function")?)))();
            match parsed {
                Ok((subject, function)) => {
                    let owner = split(&function).map(|(module, _)| module.to_string());
                    let same_module = owner.as_deref().is_ok_and(|module| module == subject.module);
                    // Les fonctions d’une dépendance déclarée dans `requires` sont accordées d’office.
                    let dependency = owner.as_deref().is_ok_and(|owner| {
                        state.space().and_then(|space| space.module(&subject.module)).is_ok_and(|m| m.requires_module(owner))
                    });
                    if same_module || dependency {
                        Ok(Value::Null)
                    } else {
                        state.port::<dyn crate::accounts::api::Consents>().ensure(
                            state,
                            &subject,
                            &format!("function:{function}"),
                            &format!("la fonction {function}"),
                        )
                        .await
                        .map(|_| Value::Null)
                    }
                }
                Err(error) => Err(error),
            }
        }
        "journal.record" => (|| {
            let kind: String = arg(args, "kind")?;
            let subject: String = arg(args, "subject")?;
            let ok: bool = arg(args, "ok")?;
            let summary: String = arg(args, "summary")?;
            let duration: Option<u64> = opt_arg(args, "durationMs")?;
            journal(state, &kind, &subject, ok, duration, &summary, args.get("detail").filter(|v| !v.is_null()));
            Ok(Value::Null)
        })(),
        "journal.list" => (|| {
            let kind: Option<String> = opt_arg(args, "kind")?;
            let subject: Option<String> = opt_arg(args, "subject")?;
            let module: Option<String> = opt_arg(args, "module")?;
            let limit: Option<u32> = opt_arg(args, "limit")?;
            let space = state.space()?.key();
            let db = db(state)?;
            let filter = app_db::JournalFilter { kind: kind.as_deref(), subject: subject.as_deref(), module: module.as_deref() };
            let mut entries = app_db::read_journal_filtered(&db, &space, &filter, limit.unwrap_or(200).min(1000))?;
            // Résumés et erreurs sont gardés en français ; ils se montrent dans la langue de l’utilisateur.
            for entry in &mut entries {
                if let Some(summary) = entry["summary"].as_str() {
                    entry["summary"] = json!(crate::kernel::i18n::translate(summary));
                }
                if let Some(error) = entry["detail"]["error"].as_str() {
                    entry["detail"]["error"] = json!(crate::kernel::i18n::translate(error));
                }
            }
            Ok(Value::Array(entries))
        })(),
        // Page Activité : les dernières exécutions de chaque élément qui tourne seul, pour sa courbe de durée.
        "journal.recentRuns" => (|| {
            let per: Option<u32> = opt_arg(args, "per")?;
            let space = state.space()?.key();
            let db = db(state)?;
            app_db::recent_runs(&db, &space, &["automation", "schedule", "webhook", "job", "sync"], per.unwrap_or(12).clamp(1, 50))
        })(),
        "grants.list" => (|| {
            let space = state.space()?.key();
            let db = db(state)?;
            Ok(Value::Array(app_db::list_grants(&db, &space)?))
        })(),
        "grants.revoke" => (|| {
            let subject: String = arg(args, "subject")?;
            let resource: String = arg(args, "resource")?;
            let space = state.space()?.key();
            {
                let db = db(state)?;
                app_db::revoke(&db, &space, &subject, &resource)?;
            }
            state.emit(crate::accounts::api::GRANTS_CHANGED, Value::Null);
            Ok(Value::Null)
        })(),
        // Réglages › Accès : « Annuler », juste après un retrait.
        "grants.restore" => (|| {
            let subject: String = arg(args, "subject")?;
            let resource: String = arg(args, "resource")?;
            let space = state.space()?.key();
            {
                let db = db(state)?;
                app_db::grant(&db, &space, &subject, &resource)?;
            }
            state.emit(crate::accounts::api::GRANTS_CHANGED, Value::Null);
            Ok(Value::Null)
        })(),
        _ => return None,
    })
}
