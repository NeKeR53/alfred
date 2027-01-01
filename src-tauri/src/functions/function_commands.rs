//! Les commandes : déclarer, retirer et appeler une fonction ; le journal et les accès accordés.

use std::sync::Arc;

use serde_json::{json, Value};

use crate::accounts::api::Subject;
use crate::functions::adapters;
use crate::functions::function_call::call_in;
use crate::functions::function_run::split;
use crate::functions::run_journal::{db, journal};
use crate::functions::scripts::Runtime;
use crate::kernel::app_db;
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::space::valid_id;
use crate::kernel::state::AppState;
use crate::space::api::{FunctionDecl, ModuleManifest, Uses};

/// Une fonction `draft` est une écriture (AP-31) : la règle dite par `declare_function` et par `check`.
pub fn draft_needs_write() -> AppError {
    AppError::new("`draft: true` va avec `effect: \"write\"` : un brouillon est une écriture chez le service. Déclare `effect: \"write\"`, ou retire `draft`.")
}

fn declaration_for(manifest: &ModuleManifest, id: &str) -> AppResult<FunctionDecl> {
    manifest.functions.iter().find(|declared| declared.id == id).cloned().ok_or_else(|| AppError::new("Fonction inconnue."))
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
            adapters::function_sources::make_room(&file)?;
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
            if let Err(error) = adapters::function_sources::delete(&file) {
                log::warn!("fichier de la fonction {reference} non supprimé ({}) : {error}", file.display());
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
