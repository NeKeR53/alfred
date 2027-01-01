//! Les commandes de la page et des agents.

use super::definition::{stop_reason, legacy_reason};
use chrono::{Local, NaiveDateTime, Utc};
use crate::accounts::api::Subject;
use crate::agents::api::Runs;
use crate::kernel::error::{AppError, AppResult, arg, opt_arg};
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use serde_json::{Value, json};
use std::sync::Arc;
use super::adapters::store::{delete_automation, generate_secret, load, load_all, lock_db, slug, store};
use super::agent_turn::agent_scope;
use super::check::{check, page_problem};
use super::context::mixed_text;
use super::cron::Cron;
use super::definition::{Action, Automation, MAX_AGENT_MINUTES, Step, Supervision, TIME_PASSED, Trigger, empty_object, existing};
use super::execution::{refuse, run};
use super::incoming::url_of;
use super::journal::log_line;
use super::origin::Origin;
use super::slot::{is_running, passage, stop_passage};
use super::launch;
use super::listening;
use super::timed;
use super::owners;
use super::reports;
use super::unseen;
use super::instant;
use super::adapters::files;

/// État lisible : `active`, `paused`, `invalid`.
pub(super) fn status_of(state: &AppState, space: &Space, automation: &Automation) -> (&'static str, Option<String>) {
    let stopped = stop_reason(automation).map(str::to_string);
    let problem = stopped.or_else(|| check(state.port::<dyn Runs>().as_ref(), space, automation).err().map(|error| error.message)).or_else(|| page_problem(state, space, automation));
    let status = if automation.done_at.is_some() {
        "done"
    } else if problem.is_some() {
        "invalid"
    } else if automation.enabled {
        "active"
    } else {
        "paused"
    };
    (status, problem)
}

pub(super) fn script_file(kept: &dyn Runs, space: &Space, automation: &Automation) -> Option<String> {
    let Action::Script { function, .. } = &automation.action else { return None };
    if crate::agents::api::parse(function).is_some() {
        return kept.script_file(space, function).ok().map(|file| file.to_string_lossy().to_string());
    }
    let (module, name) = function.split_once('/')?;
    Some(space.function_file(module, name).to_string_lossy().to_string())
}

pub(super) fn describe(state: &AppState, space: &Space, automation: &Automation, now: NaiveDateTime, owners: &owners::Owners) -> Value {
    let key = space.key();
    let (status, problem) = status_of(state, space, automation);
    let listening = state.listening.of(&key, &automation.id);
    // Une écoute attend presque toujours : elle ne « travaille » que si un agent y est lancé.
    let working = passage(&key, &automation.id)
        .is_some_and(|passage| listening.is_none() || passage.conversation.lock().is_ok_and(|conversation| conversation.is_some()));
    let next = match &automation.trigger {
        Trigger::Cron { cron } if status == "active" => {
            Cron::parse(cron).ok().and_then(|cron| cron.next_after(now)).and_then(crate::kernel::clock::to_iso)
        }
        _ => None,
    };
    let ahead = ahead_of(state, &key, automation, status);
    let next = next.or_else(|| ahead.next.map(instant::iso));
    json!({
        "id": automation.id,
        "name": automation.name,
        "action": automation.action,
        "summary": crate::kernel::i18n::tr(&automation.action.label()),
        "trigger": automation.trigger,
        "enabled": automation.enabled,
        "status": status,
        "problem": problem.as_deref().map(crate::kernel::i18n::translate),
        "createdBy": automation.created_by,
        "createdAt": automation.created_at,
        // Illisible, ou d’une ancienne forme (A-36) : elle ne part plus, par aucun déclencheur.
        "stopped": stop_reason(automation).is_some(),
        "running": working,
        // En continu (A-35) : depuis quand l’écoute marche ; rien si elle est en pause ou en panne.
        "listeningSince": listening.flatten(),
        "lastRunAt": automation.last_run_at,
        // « En cours » sans passage : Alfred s’est fermé pendant qu’il tournait. Rien ne tourne plus (AP-66).
        "lastStatus": automation.last_status.as_deref().map(|last| if last == "running" && !is_running(&key, &automation.id) { "stopped" } else { last }),
        "lastError": automation.last_error.as_deref().map(crate::kernel::i18n::translate),
        "lastTrigger": automation.last_trigger.as_deref().map(crate::kernel::i18n::translate),
        "lastConversation": automation.last_conversation,
        "nextRunAt": next,
        "nextEvent": ahead.event,
        "sourceError": ahead.source_error.as_deref().map(crate::kernel::i18n::translate),
        "doneAt": automation.done_at,
        "doneStatus": done_status(&key, automation),
        "scriptFile": script_file(state.port::<dyn Runs>().as_ref(), space, automation),
        "url": (automation.trigger == Trigger::Webhook).then(|| url_of(state, &automation.id)).flatten(),
        // A-27 : le responsable en vigueur (donné, sinon l’agent lancé, sinon Alfred), et celui choisi s’il l’est.
        "owner": owners::owner_of(automation, owners),
        "ownerSet": automation.owner,
        "supervision": automation.supervision,
        "unseenFailure": automation.unseen_failure,
    })
}

/// Le prochain départ d’un « une fois » ou d’un agenda, lu dans la base seule.
pub(super) fn ahead_of(state: &AppState, key: &str, automation: &Automation, status: &str) -> timed::Ahead {
    if !matches!(automation.trigger, Trigger::Once { .. } | Trigger::Calendar(_)) || status == "invalid" {
        return timed::Ahead::default();
    }
    lock_db(state).map(|db| timed::ahead(&db, key, automation, Utc::now())).unwrap_or_default()
}

/// L’issue d’une « faite » ; « en cours » sans passage : Alfred s’est fermé pendant qu’elle tournait.
pub(super) fn done_status<'a>(key: &str, automation: &'a Automation) -> Option<&'a str> {
    automation.done_status.as_deref().map(|done| if done == "running" && !is_running(key, &automation.id) { "stopped" } else { done })
}

/// Fonctions que peut viser une automatisation, par module, avec les comptes des clients qu’elles utilisent.
pub(super) async fn catalog(state: &Arc<AppState>, space: &Space) -> Vec<Value> {
    let services = state.port::<dyn crate::accounts::api::Services>();
    let mut items = Vec::new();
    for module in space.module_ids() {
        let Ok(manifest) = space.module(&module) else { continue };
        for function in &manifest.functions {
            let needs: Vec<String> = if function.uses.clients.is_empty() {
                manifest.clients.iter().map(|need| need.id.clone()).collect()
            } else {
                function.uses.clients.clone()
            };
            let mut instances = Vec::new();
            for need in needs {
                let subject = Subject {
                    kind: "function".into(),
                    module: module.clone(),
                    reference: format!("{module}/{}", function.id),
                    instance: None,
                    accounts: Default::default(),
                    examples: false,
                };
                let Ok(Value::Array(found)) = services.accounts_for(state, &subject, &need) else {
                    continue;
                };
                for instance in found {
                    instances.push(json!({ "client": need, "id": instance["id"], "label": instance["label"] }));
                }
            }
            items.push(json!({
                "reference": format!("{module}/{}", function.id),
                "module": module,
                "moduleName": manifest.name,
                "id": function.id,
                "description": function.description,
                "runtime": function.runtime,
                "instances": instances,
            }));
        }
    }
    items.extend(state.port::<dyn Runs>().script_catalog(state, space));
    items
}

/// Définition lue dans les arguments d’une commande ou d’un outil de l’agent. `action` donne l’action ; à défaut,
/// `function` (avec `input` et `instance`) est une seule étape.
pub(super) fn from_args(args: &Value, previous: Option<&Automation>, created_by: &str, taken: &[String]) -> AppResult<Automation> {
    let name: String = opt_arg::<String>(args, "name")?
        .or_else(|| previous.map(|previous| previous.name.clone()))
        .unwrap_or_default()
        .trim()
        .to_string();
    let id = match (opt_arg::<String>(args, "id")?, previous) {
        (Some(id), _) => id,
        (None, Some(previous)) => previous.id.clone(),
        (None, None) => {
            let base = slug(&name);
            let mut id = base.clone();
            let mut n = 2;
            while taken.contains(&id) {
                id = format!("{base}-{n}");
                n += 1;
            }
            id
        }
    };
    let trigger: Trigger = match args.get("trigger") {
        Some(value) if !value.is_null() => serde_json::from_value(value.clone()).map_err(|_| {
            AppError::new("Déclencheur invalide : { \"kind\": \"cron\", \"cron\": \"0 8 * * 1-5\" }, { \"kind\": \"once\", \"at\": \"2027-01-05T09:50\" }, { \"kind\": \"calendar\", \"source\": \"<agent>/scripts/agenda.ts\", \"minutes\": -10 }, { \"kind\": \"webhook\" }, { \"kind\": \"script\" }, { \"kind\": \"continuous\" } ou { \"kind\": \"state\", \"state\": \"module/etat\", \"params\": {} }.")
        })?,
        _ => previous.map(|previous| previous.trigger.clone()).ok_or_else(|| AppError::new("Déclencheur absent."))?,
    };
    let action = match (args.get("action").filter(|value| !value.is_null()), opt_arg::<String>(args, "function")?) {
        (Some(value), _) => serde_json::from_value::<Action>(value.clone()).map_err(|error| {
            AppError::new(format!(
                "Action invalide ({error}) : {{ \"kind\": \"steps\", \"steps\": [{{ \"function\": \"module/fonction\", \"input\": {{}} }}] }} ou {{ \"kind\": \"script\", \"function\": \"module/fonction\" ou \"scripts/<nom>.ts\" }}."
            ))
        })?,
        (None, Some(function)) => {
            // Forme courte : une fonction. Une entrée ou un compte omis gardent ceux de l’étape unique d’avant.
            let before = match previous.map(|previous| &previous.action) {
                Some(Action::Steps { steps }) if steps.len() == 1 => Some(&steps[0]),
                _ => None,
            };
            let input = match args.get("input") {
                Some(Value::Null) | None => before.map(|step| step.input.clone()).unwrap_or_else(empty_object),
                Some(value) => value.clone(),
            };
            let instance = match args.get("instance") {
                None => before.and_then(|step| step.instance.clone()),
                Some(Value::Null) => None,
                Some(_) => opt_arg::<String>(args, "instance")?.filter(|value| !value.is_empty()),
            };
            Action::Steps { steps: vec![Step::function(function, input, instance)] }
        }
        (None, None) => {
            let mut action = previous.map(|previous| previous.action.clone()).ok_or_else(|| AppError::new("Action absente."))?;
            // Une entrée seule modifie l’étape unique.
            if let (Some(input), Action::Steps { steps }) = (args.get("input").filter(|v| !v.is_null()), &mut action) {
                if let [step] = steps.as_mut_slice() {
                    step.input = input.clone();
                }
            }
            action
        }
    };
    // A-27 : responsable donné ou gardé ; vide ou « alfred » : celui que l’action lance, sinon Alfred.
    let owner = match args.get("owner") {
        None => previous.and_then(|previous| previous.owner.clone()),
        Some(Value::Null) => None,
        Some(_) => opt_arg::<String>(args, "owner")?
            .map(|owner| owner.trim().to_string())
            .filter(|owner| !owner.is_empty() && owner != crate::agents::api::ALFRED),
    };
    let supervision: Supervision = match args.get("supervision") {
        None | Some(Value::Null) => previous.map(|previous| previous.supervision.clone()).unwrap_or_default(),
        Some(value) => serde_json::from_value(value.clone()).map_err(|_| {
            AppError::new("Supervision invalide : { \"exceptions\": true, \"exceptionIf\": \"$steps.2.confidence < 0.7\", \"review\": \"never\" | \"daily\" | \"weekly\", \"notify\": false }.")
        })?,
    };
    let mut secret = previous.and_then(|previous| previous.secret.clone());
    if trigger == Trigger::Webhook && secret.is_none() {
        secret = Some(generate_secret());
    }
    if trigger != Trigger::Webhook {
        secret = None;
    }
    Ok(Automation {
        id,
        name,
        action,
        trigger,
        enabled: previous.is_some_and(|previous| previous.enabled),
        validated: previous.and_then(|previous| previous.validated.clone()),
        created_by: previous.map(|previous| previous.created_by.clone()).unwrap_or_else(|| created_by.to_string()),
        created_at: previous.map(|previous| previous.created_at.clone()).unwrap_or_else(crate::kernel::app_db::now),
        secret,
        last_run_at: None,
        last_status: None,
        last_error: None,
        last_trigger: None,
        last_conversation: None,
        owner,
        supervision: Supervision { exception_if: supervision.exception_if.map(|text| text.trim().to_string()).filter(|text| !text.is_empty()), ..supervision },
        unseen_failure: previous.is_some_and(|previous| previous.unseen_failure),
        last_review: previous.and_then(|previous| previous.last_review.clone()),
        done_at: previous.and_then(|previous| previous.done_at.clone()),
        done_status: previous.and_then(|previous| previous.done_status.clone()),
        armed_at: previous.and_then(|previous| previous.armed_at.clone()),
        target: previous.and_then(|previous| previous.target.clone()),
    })
}

/// Déclencheur daté : ce qui change à l’enregistrement. Rend vrai si le déclencheur est neuf : un « une fois » passé
/// est alors une erreur, et une « faite » redevient active.
pub(super) fn timing(automation: &mut Automation, previous: Option<&Automation>, kept: &dyn Runs, space: &Space, caller: Option<&str>) -> AppResult<bool> {
    automation.trigger.settle(kept, space, caller)?;
    let fresh = previous.is_none_or(|previous| previous.trigger != automation.trigger);
    if let Trigger::Once { at, .. } = &automation.trigger {
        if fresh && instant::parse_instant(at).is_some_and(|at| at <= Utc::now()) {
            return Err(AppError::new(TIME_PASSED));
        }
    }
    if fresh {
        automation.done_at = None;
        automation.done_status = None;
    }
    Ok(fresh)
}

/// « Reprendre » un « une fois » dont l’heure est passée ne le lance pas.
pub(super) fn resumable(automation: &Automation) -> AppResult<()> {
    match &automation.trigger {
        Trigger::Once { at, .. } if instant::parse_instant(at).is_some_and(|at| at <= Utc::now()) => Err(AppError::new(TIME_PASSED)),
        _ => Ok(()),
    }
}

/// Conversion d’une ancienne forme (A-36) : son responsable reste, même s’il se déduisait de l’agent qu’elle lançait.
pub(super) fn keep_owner(args: &Value, previous: Option<&Automation>, automation: &mut Automation, owners: &owners::Owners) {
    let Some(previous) = previous.filter(|previous| legacy_reason(previous).is_some()) else { return };
    if args.get("owner").is_none_or(Value::is_null) && previous.owner.is_none() {
        automation.owner = Some(owners::owner_of(previous, owners));
    }
}

/// Création ou modification par l’utilisateur (page Automatisations) : son geste vaut validation.
pub(super) fn save(state: &AppState, args: &Value) -> AppResult<Value> {
    let kept = state.port::<dyn Runs>();
    let space = state.space()?;
    let key = space.key();
    let owners = owners::trigger_owners(state);
    let db = lock_db(state)?;
    let previous = match opt_arg::<String>(args, "id")? {
        Some(id) => load(&db, &key, &id)?,
        None => None,
    };
    let taken: Vec<String> = load_all(&db, &key)?.into_iter().map(|automation| automation.id).collect();
    let mut automation = from_args(args, previous.as_ref(), "user", &taken)?;
    let fresh = timing(&mut automation, previous.as_ref(), kept.as_ref(), &space, None)?;
    launch::refuse_forms(&automation, previous.as_ref())?;
    keep_owner(args, previous.as_ref(), &mut automation, &owners);
    check(kept.as_ref(), &space, &automation)?;
    if let Some(problem) = page_problem(state, &space, &automation) {
        return Err(AppError::new(problem));
    }
    automation.validated = Some(automation.fingerprint(kept.as_ref(), &space));
    automation.enabled = opt_arg::<bool>(args, "enabled")?.unwrap_or(previous.is_none() || automation.enabled);
    let resumed = automation.enabled && previous.as_ref().is_some_and(|previous| !previous.enabled);
    if resumed && !fresh {
        resumable(&automation)?;
    }
    store(&db, &key, &automation)?;
    if fresh || resumed {
        timed::arm(&db, &key, &automation.id, Utc::now(), fresh)?;
    }
    drop(db);
    state.listening.changed();
    state.emit("automations:changed", Value::Null);
    Ok(json!({ "id": automation.id }))
}

/// Création ou modification par un agent (Alfred, un agent à fiche, un worker, un passage), dans tout mode : la demande
/// vaut accord, l’automatisation est active tout de suite (2026-12-22 : « si je l’ai demandé, c’est que je la veux »,
/// `docs/garde-fous.md`). Aucune carte, aucun état « à valider ». Celle que l’utilisateur avait mise en pause y reste.
/// `caller` : l’agent qui la crée ; « scripts/<nom>.ts » est son script gardé (AP-97).
pub fn save_from(state: &AppState, caller: &str, args: &Value) -> AppResult<Value> {
    let kept = state.port::<dyn Runs>();
    let space = state.space()?;
    let key = space.key();
    let owners = owners::trigger_owners(state);
    let db = lock_db(state)?;
    let id: Option<String> = opt_arg(args, "id")?;
    let previous = match &id {
        Some(id) => load(&db, &key, id)?,
        None => None,
    };
    let taken: Vec<String> = load_all(&db, &key)?.into_iter().map(|automation| automation.id).collect();
    let mut automation = from_args(args, previous.as_ref(), "agent", &taken)?;
    automation.action.qualify_scripts(kept.as_ref(), &space, caller);
    let fresh = timing(&mut automation, previous.as_ref(), kept.as_ref(), &space, Some(caller))?;
    launch::refuse_forms(&automation, previous.as_ref())?;
    keep_owner(args, previous.as_ref(), &mut automation, &owners);
    check(kept.as_ref(), &space, &automation)?;
    if let Some(problem) = page_problem(state, &space, &automation) {
        return Err(AppError::new(problem));
    }
    let print = automation.fingerprint(kept.as_ref(), &space);
    let unchanged = previous.as_ref().is_some_and(|previous| previous.fingerprint(kept.as_ref(), &space) == print);
    let paused = previous.as_ref().is_some_and(|previous| !previous.enabled && previous.validated.is_some());
    automation.validated = Some(print);
    automation.enabled = !paused;
    store(&db, &key, &automation)?;
    if fresh || (automation.enabled && previous.as_ref().is_some_and(|previous| !previous.enabled)) {
        timed::arm(&db, &key, &automation.id, Utc::now(), fresh)?;
    }
    drop(db);
    state.listening.changed();
    let (status, problem) = if unchanged { ("unchanged", None) } else { status_of(state, &space, &automation) };
    if status == "active" {
        let title = crate::kernel::i18n::fr(format!("Automatisation « {} » active, à votre demande", automation.name));
        log_line(state, "agent", &format!("automation:{}", automation.id), true, None, &title, None);
        state.emit(
            "agent:notice",
            json!({ "title": crate::kernel::i18n::tr(&title), "description": crate::kernel::i18n::tr("Elle se change ou se met en pause dans la page Activité.") }),
        );
    }
    state.emit("automations:changed", Value::Null);
    let mixed = match &automation.action {
        Action::Steps { steps } => steps.iter().enumerate().find_map(|(index, step)| Some((index + 1, mixed_text(&step.input)?))),
        _ => None,
    };
    let hint = mixed.map(|(step, text)| {
        format!("Étape {step} : « {text} » part tel quel, la référence n’y est pas remplacée. Une référence est tout le texte : la fonction d’avant compose le message et le rend (`return {{ message }}`), et l’étape écrit `\"$prev.message\"`.")
    });
    let empty = automation.action.empty_scripts(kept.as_ref(), &space);
    let empty = (!empty.is_empty())
        .then(|| format!("Sans aucun code, seulement des commentaires : {}. Le passage réussira sans rien faire. Écris le code entier, puis essaie-le par `alfred run`.", empty.join(", ")));
    let listening = listening::hint(kept.as_ref(), &space, &automation).filter(|_| empty.is_none());
    let hint = Some([hint, empty, listening].into_iter().flatten().collect::<Vec<_>>().join(" ")).filter(|hint| !hint.is_empty());
    Ok(json!({
        "id": automation.id,
        "status": status,
        "problem": problem,
        "hint": hint,
        "next": match status {
            "active" => "Elle est active. Dis en une phrase ce qu’elle fait et quand ; rien ne tourne quand Alfred est fermé.",
            "paused" => "Modification enregistrée. L’utilisateur l’avait mise en pause : elle y reste, il la relance dans la page Activité.",
            "invalid" => "Enregistrée, mais elle ne peut pas encore tourner : `problem` dit pourquoi. Corrige-le, puis dis-le en une phrase.",
            _ => "Rien n’a changé : l’automatisation garde son état.",
        },
    }))
}

/// Création ou modification par un agent, pour les tests.
#[cfg(test)]
pub fn agent_save(state: &AppState, args: &Value) -> AppResult<Value> {
    save_from(state, crate::agents::api::ALFRED, args)
}

/// Retrait par l’agent, quel que soit son auteur (AP-101) ; le Journal garde ce qu’elle faisait.
pub fn agent_remove(state: &AppState, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    let key = space.key();
    let id: String = arg(args, "id")?;
    let db = lock_db(state)?;
    let automation = existing(&db, &key, &id)?;
    delete_automation(&db, &key, &id)?;
    timed::forget(&db, &key, &id)?;
    drop(db);
    state.listening.changed();
    let title = crate::kernel::i18n::fr(format!("Automatisation « {} » supprimée par un agent", automation.name));
    let before = json!({ "action": automation.action, "trigger": automation.trigger });
    log_line(state, "agent", &format!("automation:{id}"), true, None, &title, Some(&json!({ "before": before })));
    state.emit("automations:changed", Value::Null);
    Ok(json!({ "removed": id }))
}

/// Liste d’un agent : les automatisations dont il répond (A-38), ou toutes avec `all`. Builder ne répond d’aucune : il les
/// voit toutes, comme une commande sans conversation d’agent.
pub fn agent_list_of(state: &AppState, conversation: &str, args: &Value) -> AppResult<Value> {
    let listed = agent_list(state)?;
    let caller = state.port::<dyn crate::agents::api::Roster>().agent_of(state, conversation);
    if opt_arg::<bool>(args, "all")?.unwrap_or(false) || caller == crate::agents::api::BUILDER {
        return Ok(listed);
    }
    let Value::Array(all) = listed else { return Ok(listed) };
    Ok(Value::Array(all.into_iter().filter(|line| line["owner"] == caller.as_str()).collect()))
}

/// Liste pour l’agent : sans secret, sans adresse à appeler lui-même.
pub fn agent_list(state: &AppState) -> AppResult<Value> {
    let space = state.space()?;
    let key = space.key();
    let owners = owners::trigger_owners(state);
    let all = load_all(&*lock_db(state)?, &key)?;
    Ok(Value::Array(
        all.iter()
            .map(|automation| {
                let (status, problem) = status_of(state, &space, automation);
                let ahead = ahead_of(state, &key, automation, status);
                let hint = legacy_reason(automation).map(|_| {
                    format!("À convertir par `create_automation` avec `id` « {} » : action `script` (ou `steps` de fonctions). La consigne et l’agent de `action` passent dans `launch` : {}. Ne redonne ni `trigger`, ni `name`, ni `supervision` : ils restent. `scripts/x.ts` désigne ton carnet ; le script d’un autre agent : `<agent>/scripts/x.ts`.", automation.id, launch::FORM)
                });
                json!({
                    "id": automation.id,
                    "name": automation.name,
                    "action": automation.action,
                    "trigger": automation.trigger,
                    "status": status,
                    "problem": problem,
                    "hint": hint,
                    "createdBy": automation.created_by,
                    "listeningSince": state.listening.of(&key, &automation.id).flatten(),
                    "nextRunAt": ahead.next.map(instant::iso).or_else(|| match &automation.trigger {
                        Trigger::Cron { cron } if status == "active" => Cron::parse(cron).ok().and_then(|cron| cron.next_after(Local::now().naive_local())).and_then(crate::kernel::clock::to_iso),
                        _ => None,
                    }),
                    "nextEvent": ahead.event,
                    "sourceError": ahead.source_error,
                    "doneAt": automation.done_at,
                    "doneStatus": done_status(&key, automation),
                    "lastRunAt": automation.last_run_at,
                    "lastStatus": automation.last_status,
                    "lastError": automation.last_error,
                    "lastConversation": automation.last_conversation,
                    "owner": owners::owner_of(automation, &owners),
                    "supervision": automation.supervision,
                })
            })
            .collect(),
    ))
}

/// Ancienne forme (A-36) : à l’arrivée de cette version, une seule notification par espace dit lesquelles sont
/// arrêtées. Demandée par l’interface quand elle peut la montrer ; rendue une fois, puis plus jamais.
pub(super) fn stopped_notice(state: &Arc<AppState>) -> AppResult<Value> {
    let space = state.space()?;
    let key = space.key();
    let flag = format!("automations.stoppedNotice:{key}");
    let names: Vec<String> = {
        let db = lock_db(state)?;
        if crate::kernel::app_db::get_setting(&db, &flag)?.is_some() {
            return Ok(Value::Null);
        }
        let names: Vec<String> = load_all(&db, &key)?
            .into_iter()
            .filter(|automation| automation.enabled && legacy_reason(automation).is_some())
            .map(|automation| automation.name)
            .collect();
        if names.is_empty() {
            return Ok(Value::Null);
        }
        crate::kernel::app_db::set_setting(&db, &flag, &json!(true))?;
        names
    };
    let listed = names.join(", ");
    let (title, body) = if names.len() == 1 {
        (
            crate::kernel::i18n::fr("1 automatisation arrêtée").to_string(),
            crate::kernel::i18n::fr(format!("Elle lançait un agent directement : {listed}. Rien n’est effacé. Alfred peut la convertir en script.")),
        )
    } else {
        (
            crate::kernel::i18n::fr(format!("{} automatisations arrêtées", names.len())),
            crate::kernel::i18n::fr(format!("Elles lançaient un agent directement : {listed}. Rien n’est effacé. Alfred peut les convertir en scripts.")),
        )
    };
    state.port::<dyn crate::kernel::contracts::user::Attention>().tell(
        state,
        crate::kernel::contracts::user::News {
            agent: crate::agents::api::ALFRED,
            title: &crate::kernel::i18n::translate(&title),
            body: Some(&crate::kernel::i18n::translate(&body)),
            failed: true,
            ..Default::default()
        },
    );
    Ok(json!({ "names": names }))
}

/// Module local qui range les scripts créés depuis la page.
pub const SCRIPTS_MODULE: &str = "automatisations";

/// Crée un script vide (une fonction du module `automatisations`, créé au besoin) et rend sa référence et son
/// fichier. Le fichier n’est jamais écrasé.
pub(super) async fn new_script(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    let name: String = arg(args, "name")?;
    let runtime: String = opt_arg(args, "runtime")?.unwrap_or_else(|| "python".into());
    if !matches!(runtime.as_str(), "python" | "ts") {
        return Err(AppError::new("Un script s’écrit en Python ou en TypeScript."));
    }
    if space.module(SCRIPTS_MODULE).is_err() {
        space.write_module(&crate::space::api::ModuleManifest {
            id: SCRIPTS_MODULE.into(),
            name: "Automatisations".into(),
            ..Default::default()
        })?;
    }
    let manifest = space.module(SCRIPTS_MODULE)?;
    let base = slug(&name).replace("automatisation", "script");
    let mut id = base.clone();
    let mut n = 2;
    while manifest.functions.iter().any(|declared| declared.id == id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    let declared = state.port::<dyn crate::functions::api::Functions>().declare(state, json!({
            "module": SCRIPTS_MODULE,
            "id": id,
            "description": format!("Script de l’automatisation « {name} »."),
            "runtime": runtime,
        })).await?;
    let file = std::path::PathBuf::from(declared["file"].as_str().unwrap_or_default());
    if !files::has_script(&file) {
        let template = if runtime == "python" {
            format!(
                "# Script de l’automatisation « {name} » : il enchaîne des fonctions de l’espace.\n\
# Entrée : l’objet JSON lu sur stdin ; entree[\"event\"] porte ce qu’apporte le déclencheur.\n\
# Sortie : un objet JSON écrit sur stdout. Alfred le relit à chaque passage.\n\
import json\nimport sys\n\nimport alfred\n\nentree = json.load(sys.stdin)\n\
# resultat = alfred.functions.call(\"module/fonction\", {{\"cle\": \"valeur\"}})\n\
# if resultat.get(\"total\", 0) > 0:\n#     alfred.functions.call(\"module/autre\", {{\"total\": resultat[\"total\"]}})\n\
print(json.dumps({{\"ok\": True}}))\n"
            )
        } else {
            format!(
                "// Script de l’automatisation « {name} » : il enchaîne des fonctions de l’espace.\n\
// `entree.event` porte ce qu’apporte le déclencheur. Alfred le relit à chaque passage.\n\
import {{ functions }} from \"@alfred/sdk\";\n\n\
export default async function (entree: {{ event?: unknown }}) {{\n\
  // const resultat = await functions.call<{{ total: number }}>(\"module/fonction\", {{ cle: \"valeur\" }});\n\
  // if (resultat.total > 0) await functions.call(\"module/autre\", {{ total: resultat.total }});\n\
  void functions;\n  return {{ ok: true }};\n}}\n"
            )
        };
        crate::kernel::blocking::run(|| files::write_script(&file, &template))?;
    }
    state.emit("space:changed", Value::Null);
    Ok(json!({ "reference": format!("{SCRIPTS_MODULE}/{id}"), "file": file.to_string_lossy() }))
}

/// Déclenchement par un script, une fonction ou une page de l’espace (SDK `automations.trigger`).
pub(super) async fn trigger_from_script(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let subject: Subject = arg(args, "subject")?;
    let id: String = arg(args, "id")?;
    let space = state.space()?;
    let key = space.key();
    let automation = crate::kernel::blocking::run(|| existing(&*lock_db(state)?, &key, &id))?;
    let origin = Origin::Script(subject.reference.clone());
    if automation.trigger != Trigger::Script {
        return Err(refuse(state, &id, &origin, crate::kernel::i18n::fr("elle ne se lance pas par un script (voir son déclencheur)")));
    }
    let event = args.get("event").cloned().filter(|event| !event.is_null());
    let event = json!({ "from": subject.reference, "data": event });
    run(state, &key, &automation, origin, Some(event)).await
}

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if !command.starts_with("automations.") && command != "frame.automations.trigger" {
        return None;
    }
    let state = state.clone();
    Some(
        async move {
            let space = state.space()?;
            let key = space.key();
            let id = || arg::<String>(args, "id");
            match command {
                "automations.list" => {
                    let now = Local::now().naive_local();
                    let items: Vec<Value> = crate::kernel::blocking::run(|| -> AppResult<Vec<Value>> {
                        let owners = owners::trigger_owners(&state);
                        let all = load_all(&*lock_db(&state)?, &key)?;
                        Ok(all.iter().map(|a| describe(&state, &space, a, now, &owners)).collect())
                    })?;
                    Ok(json!({
                        "automations": items,
                        "functions": catalog(&state, &space).await,
                        "baseUrl": url_of(&state, ""),
                        "maxAgentMinutes": MAX_AGENT_MINUTES,
                    }))
                }
                "automations.save" => save(&state, args),
                "automations.setEnabled" => crate::kernel::blocking::run(|| {
                    let enabled: bool = arg(args, "enabled")?;
                    let db = lock_db(&state)?;
                    let mut automation = existing(&db, &key, &id()?)?;
                    let resumed = enabled && !automation.enabled;
                    if resumed {
                        resumable(&automation)?;
                    }
                    automation.enabled = enabled;
                    store(&db, &key, &automation)?;
                    // En pause, rien ne reste en attente ; reprise, l’agenda repart de maintenant.
                    if resumed || !enabled {
                        let armed = automation.armed_at.as_deref().and_then(instant::parse_instant).filter(|_| !enabled);
                        timed::arm(&db, &key, &automation.id, armed.unwrap_or_else(Utc::now), false)?;
                    }
                    drop(db);
                    state.listening.changed();
                    state.emit("automations:changed", Value::Null);
                    Ok(Value::Null)
                }),
                "automations.remove" => {
                    let id = id()?;
                    crate::kernel::blocking::run(|| -> AppResult<()> {
                        let db = lock_db(&state)?;
                        delete_automation(&db, &key, &id)?;
                        timed::forget(&db, &key, &id)
                    })?;
                    state.port::<dyn crate::kernel::contracts::user::Attention>().withdraw(&state, crate::kernel::contracts::user::Gone::Automation(&id));
                    state.listening.changed();
                    state.emit("automations:changed", Value::Null);
                    Ok(Value::Null)
                }
                "automations.stop" => {
                    let (id, aimed) = (id()?, opt_arg::<String>(args, "conversation")?);
                    // Une écoute repartirait aussitôt : « Arrêter » la met en pause. Le tour d’agent montré dans un fil
                    // s’arrête seul, l’écoute continue.
                    let paused = aimed.is_none() && crate::kernel::blocking::run(|| listening::pause(&state, &key, &id))?;
                    let stopped = stop_passage(&state, &key, &id, aimed.as_deref()).await;
                    Ok(json!({ "stopped": stopped || paused, "paused": paused }))
                }
                "automations.runNow" => {
                    let automation = crate::kernel::blocking::run(|| existing(&*lock_db(&state)?, &key, &id()?))?;
                    Ok(match run(&state, &key, &automation, Origin::Manual, None).await {
                        Ok(output) => {
                            // Arrêté : ni réussi, ni échoué (AP-81).
                            let ended = crate::kernel::blocking::run(|| existing(&*lock_db(&state)?, &key, &automation.id))?;
                            let stopped = ended.last_status.as_deref() == Some("stopped");
                            json!({ "ok": true, "output": output, "stopped": stopped })
                        }
                        Err(error) => json!({ "ok": false, "error": error.message }),
                    })
                }
                "automations.secret" => {
                    let automation = crate::kernel::blocking::run(|| existing(&*lock_db(&state)?, &key, &id()?))?;
                    let secret = automation.secret.ok_or_else(|| AppError::new("Cette automatisation n’a pas d’adresse."))?;
                    Ok(json!({ "secret": secret, "url": url_of(&state, &automation.id) }))
                }
                "automations.rotate" => crate::kernel::blocking::run(|| {
                    let db = lock_db(&state)?;
                    let mut automation = existing(&db, &key, &id()?)?;
                    if automation.trigger != Trigger::Webhook {
                        return Err(AppError::new("Cette automatisation n’a pas d’adresse."));
                    }
                    let secret = generate_secret();
                    automation.secret = Some(secret.clone());
                    store(&db, &key, &automation)?;
                    Ok(json!({ "secret": secret }))
                }),
                "automations.stoppedNotice" => crate::kernel::blocking::run(|| stopped_notice(&state)),
                "automations.report" => crate::kernel::blocking::run(|| reports::report_for_user(&state, &space, &id()?, opt_arg(args, "report")?)),
                "automations.seen" => crate::kernel::blocking::run(|| unseen::seen(&state, &space, opt_arg::<String>(args, "owner")?.as_deref())),
                "automations.newScript" => new_script(&state, args).await,
                "automations.agentScope" => agent_scope(&state, &space, args),
                "frame.automations.trigger" => trigger_from_script(&state, args).await,
                _ => Err(AppError::new(format!("Commande inconnue : {command}"))),
            }
        }
        .await,
    )
}
