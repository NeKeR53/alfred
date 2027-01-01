//! Ce que l’interface prend et exécute : tâches prêtes, actions en attente, rattachement des délégués, sessions fermées.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

use serde_json::{json, Value};

use super::status::{STATUSES, MAX_RESUMES, CLOSED_REASON, STOPPED_REASON, ENDED_WITH_PASSAGE};
use super::actions::Action;
use super::stopping::end_passage_tasks;
use super::batch::{autonomy_of, coordinator_harness, resolved, module_name, module_task_harness, goes_to_thread, open_passages, public_after_secret, inherited_autonomy};
use super::reports::report;
use crate::agents::adapters::delegation_store::{actions_of, is_delegate, open, set_actions};
use crate::agents::session::Harness;
use crate::kernel::app_db::{self, AgentScope};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;
use crate::kernel::Base;
use crate::agents::adapters::delegation_store as store;

/// Tâches parties pendant cette exécution d’Alfred : une tâche « en cours » qui n’en est pas vient d’une exécution
/// arrêtée, et plus aucune session ne la fait avancer.
pub(super) fn claimed_here() -> &'static Mutex<HashSet<String>> {
    static CLAIMED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    CLAIMED.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Interface qui ferme la session d’un délégué (rechargement : la nouvelle page ferme celles de l’ancienne). Si sa
/// tâche en est interrompue, elle reprend chez cette interface, que l’utilisateur regarde, et non dans une autre.
pub(super) fn closers(state: &AppState) -> &Mutex<HashMap<String, String>> {
    &state.delegate_closers
}

/// L’interface `owner` va fermer la session de `conversation` (`session::close`).
pub fn closing(state: &AppState, conversation: &str, owner: &str) {
    if let Ok(mut closers) = closers(state).lock() {
        closers.insert(conversation.to_owned(), owner.to_owned());
    }
}

/// Interfaces qui tiennent la session de la coordinatrice ou d’un de ses délégués en cours : ses tâches partent chez
/// elles. `live_owner` rend l’interface qui a ouvert la session d’une conversation.
pub(super) fn holders(db: &Base, coordinator: &str, live_owner: &dyn Fn(&str) -> Option<String>) -> AppResult<Vec<String>> {
    let delegates = store::running_delegates(db, coordinator)?;
    Ok(std::iter::once(coordinator.to_owned()).chain(delegates).filter_map(|conversation| live_owner(&conversation)).collect())
}

/// Tâches que l’interface `owner` doit faire avancer (`launch`) : les tâches prêtes (`start`, ou `continue` pour une
/// tâche relancée dans la conversation de son délégué), les tâches interrompues à reprendre dans la conversation de
/// leur délégué (`resume`), et celles qui ont épuisé leurs reprises, rendues en échec (`report`, avec le message à
/// déposer dans la coordinatrice). S’y ajoutent les actions de la coordinatrice (`message`, `stop`, `archive`).
/// `busy` : les tâches que cette interface fait déjà avancer ; `listening` : celles dont elle attend le tour, qui
/// peuvent recevoir une précision.
///
/// Le harnais, le modèle et l’effort sont résolus au départ (`resolved`) : une tâche relancée reprend ceux que la
/// coordinatrice a alors.
pub fn claim(state: &AppState, owner: Option<&str>, busy: &[String], listening: &[String]) -> AppResult<Vec<Value>> {
    claim_with(state, owner, busy, listening, &|conversation| crate::agents::session::owner_of(state, conversation))
}

pub(super) fn claim_with(
    state: &AppState,
    owner: Option<&str>,
    busy: &[String],
    listening: &[String],
    live_owner: &dyn Fn(&str) -> Option<String>,
) -> AppResult<Vec<Value>> {
    let db = open(&state.space()?)?;
    let mut here = claimed_here().lock().map_err(|_| AppError::new("La délégation est indisponible."))?;
    // Une tâche « en cours » laissée par une exécution arrêtée d’Alfred : plus rien ne la fait avancer.
    let running = store::running_tasks(&db)?;
    for id in running.iter().filter(|id| !here.contains(*id) && !busy.contains(id)) {
        store::interrupt_task(&db, id, STOPPED_REASON)?;
    }
    // Tâches d’un passage d’automatisation qu’aucune exécution en cours ne tient : son passage est fini (AP-25).
    let orphans = store::open_passage_coordinators(&db)?;
    let open_now = open_passages().lock().map(|open| open.clone()).unwrap_or_default();
    for coordinator in orphans.iter().filter(|coordinator| !open_now.contains(*coordinator)) {
        end_passage_tasks(&db, coordinator, ENDED_WITH_PASSAGE)?;
    }
    let mut allowed: HashMap<String, bool> = HashMap::new();
    // Une autre interface tient la coordinatrice ou un de ses délégués : ses tâches partent chez elle.
    let mut mine = |coordinator: &str| {
        *allowed.entry(coordinator.to_owned()).or_insert_with(|| {
            let holders = holders(&db, coordinator, live_owner).unwrap_or_default();
            holders.is_empty() || owner.is_some_and(|owner| holders.iter().any(|holder| holder == owner))
        })
    };
    let mut claimed = Vec::new();

    // Actions de la coordinatrice. Arrêt et archivage partent chez l’interface qui tient la session du délégué ;
    // une précision, chez celle qui attend son tour. Une précision arrivée après le rapport relance le délégué dans
    // sa conversation ; celle d’une tâche interrompue part avec sa reprise.
    let with_actions = store::tasks_with_actions(&db)?;
    for (id, coordinator, status, conversation) in with_actions {
        let Some(conversation) = conversation else {
            set_actions(&db, &id, &[])?;
            continue;
        };
        let thread = store::in_thread(&db, &id)?;
        let held_here = busy.contains(&id)
            || match live_owner(&conversation) {
                Some(holder) => Some(holder.as_str()) == owner,
                None => mine(&coordinator),
            };
        let mut kept = Vec::new();
        let mut delivered = Vec::new();
        let mut late = Vec::new();
        for action in actions_of(&db, &id)? {
            match (action.kind.as_str(), action.text.clone()) {
                ("stop" | "archive", _) if held_here => claimed.push(json!({
                    "id": id, "coordinator": coordinator, "conversation": conversation, "launch": action.kind, "thread": thread,
                })),
                ("message", Some(text)) if status == "running" && listening.contains(&id) => delivered.push(text),
                ("message", Some(text)) if STATUSES.contains(&status.as_str()) => late.push(text),
                ("message", Some(_)) if status == "running" || status == "interrupted" => kept.push(action),
                ("stop" | "archive", _) => kept.push(action),
                _ => {}
            }
        }
        if !delivered.is_empty() {
            claimed.push(json!({
                "id": id, "coordinator": coordinator, "conversation": conversation, "launch": "message", "thread": thread,
                "message": delivered.join("\n\n"),
            }));
        }
        if !late.is_empty() {
            store::ready_again(&db, &id, &late.join("\n\n"))?;
        }
        set_actions(&db, &id, &kept)?;
    }

    let pending = store::pending_tasks(&db)?;
    let mut harnesses: HashMap<String, Option<Harness>> = HashMap::new();
    for (mut task, resumes, instruction) in pending {
        let id = task["id"].as_str().unwrap_or_default().to_owned();
        if busy.contains(&id) {
            // Un fil change de session entre deux tours (AP-15) : sa mission, que l’interface suit, continue.
            if task["thread"] == true && task["status"] == "interrupted" {
                store::keep_running(&db, &id)?;
            }
            continue;
        }
        let coordinator = task["coordinator"].as_str().unwrap_or_default().to_owned();
        if !mine(&coordinator) {
            continue;
        }
        let resume = task["status"] == "interrupted";
        // Prête avec une conversation : relancée dans la conversation de son délégué.
        let continued = !resume && !task["conversation"].is_null();
        // Interrompue par la fermeture qu’une interface a demandée : elle reprend chez celle-ci.
        if resume {
            let conversation = task["conversation"].as_str().unwrap_or_default();
            let closer = closers(state).lock().ok().and_then(|closers| closers.get(conversation).cloned());
            if closer.is_some_and(|closer| Some(closer.as_str()) != owner) {
                continue;
            }
            if let Ok(mut closers) = closers(state).lock() {
                closers.remove(conversation);
            }
        }
        if resume && (resumes >= MAX_RESUMES || task["conversation"].is_null()) {
            let reason = task["summary"].as_str().unwrap_or(CLOSED_REASON).to_owned();
            let summary =
                format!("{reason} Pas de nouvelle reprise automatique après {resumes} reprises : `relaunch_task` la relance.");
            let reported = report(state, &id, &json!({ "status": "failed", "summary": summary }), "")?;
            if !reported["message"].is_null() {
                claimed.push(json!({ "id": id, "coordinator": coordinator, "launch": "report", "message": reported["message"] }));
            }
            continue;
        }
        let known = harnesses.entry(coordinator.clone()).or_insert_with(|| coordinator_harness(state, &db, &coordinator));
        let given = |key: &str| task[key].as_str().map(str::to_owned);
        let asked = Harness { provider: given("provider"), model: given("model"), effort: given("effort") };
        // Tâche portée par un module : son harnais, tel quel (le modèle par défaut du CLI compris). Un module devenu
        // secret sans modèle secret entre-temps : la tâche rend un échec, sans partir.
        let module = task["module"].as_str().map(str::to_owned);
        let own = match module.as_deref().map(|module| module_task_harness(state, module)) {
            Some(Err(error)) => {
                store::mark_running(&db, &id)?;
                let reported = report(state, &id, &json!({ "status": "failed", "summary": error.message }), "")?;
                if !reported["message"].is_null() {
                    claimed.push(json!({ "id": id, "coordinator": coordinator, "launch": "report", "message": reported["message"] }));
                }
                continue;
            }
            Some(Ok(own)) => own,
            None => None,
        };
        let (harness, inherited) = match own {
            Some(own) => (own, true),
            None => resolved(&asked, known.as_ref()),
        };
        // Coordinatrice passée sur un modèle secret depuis le lot : le délégué public ne part pas (AP-22).
        if let Some(refused) = known.as_ref().and_then(|known| public_after_secret(state, known, &harness)) {
            store::mark_running(&db, &id)?;
            let reported = report(state, &id, &json!({ "status": "failed", "summary": format!("La tâche ne part pas : {refused}") }), "")?;
            if !reported["message"].is_null() {
                claimed.push(json!({ "id": id, "coordinator": coordinator, "launch": "report", "message": reported["message"] }));
            }
            continue;
        }
        // L’agent qui mène la tâche ne peut plus travailler (fiche retirée, illisible) : le délégué ne part pas, plutôt
        // que de partir sans sa fiche.
        if let Some(Err(error)) = task["agent"].as_str().map(|agent| crate::agents::agent_roster::usable(state, agent)) {
            store::mark_running(&db, &id)?;
            let reported = report(state, &id, &json!({ "status": "failed", "summary": error.message }), "")?;
            if !reported["message"].is_null() {
                claimed.push(json!({ "id": id, "coordinator": coordinator, "launch": "report", "message": reported["message"] }));
            }
            continue;
        }
        // Une reprise emporte les précisions que la coordinatrice a données pendant l’interruption.
        let extra: Vec<String> = if resume {
            let (texts, others): (Vec<Action>, Vec<Action>) =
                actions_of(&db, &id)?.into_iter().partition(|action| action.kind == "message");
            set_actions(&db, &id, &others)?;
            texts.into_iter().filter_map(|action| action.text).collect()
        } else {
            Vec::new()
        };
        store::start_task(&db, &id, resume)?;
        here.insert(id);
        task["provider"] = json!(harness.provider);
        task["model"] = json!(harness.model);
        task["effort"] = json!(harness.effort);
        task["inherited"] = json!(inherited);
        if let Some(module) = &module {
            task["moduleName"] = json!(module_name(state, module));
            task["secret"] = json!(state.port::<dyn crate::ai::api::Secrecy>().module_secret(state, module));
        }
        task["status"] = json!("running");
        // Une mission déjà partie garde sa conversation ; une mission neuve va dans le fil de son agent (AP-46).
        if task["conversation"].is_null() {
            task["thread"] = json!(goes_to_thread(state, &task));
        }
        if task["thread"] == true {
            let agent = task["agent"].as_str().unwrap_or_default().to_owned();
            task["agentName"] = json!(agent_name(state, &agent));
            let from = crate::agents::agent_roster::agent_of(state, &coordinator);
            let from = if from == crate::agents::agent_roster::ALFRED { "Alfred".to_owned() } else { agent_name(state, &from) };
            task["rules"] = json!(crate::agents::agent_roster::mission_rules(&agent, &from));
        }
        let asked = autonomy_of(task["mode"].as_str().unwrap_or_default());
        // Même mode que sa coordinatrice (AP-68) ; un module garde le sien.
        let inherited = if module.is_none() { inherited_autonomy(state, &coordinator) } else { None };
        let own = task["agent"].as_str().is_some_and(|agent| crate::agents::agent_roster::agent_of(state, &coordinator) == agent);
        // La fiche de l’agent visé dit son mode (AP-100) ; un worker de l’agent garde celui de la conversation qui le lance.
        let card = task["agent"].as_str().filter(|_| !own && module.is_none()).and_then(|agent| crate::agents::agent_roster::card_autonomy(state, agent));
        task["autonomy"] = json!(match inherited {
            _ if card.is_some() => card.as_deref().unwrap_or_default(),
            // « complet », déjà borné par celui de la coordinatrice au moment du lot, sauf pour l’agent à fiche.
            Some(_) if asked == "auto" && !own => asked,
            Some(inherited) => inherited,
            None => asked,
        });
        task["launch"] = json!(if resume {
            "resume"
        } else if continued {
            "continue"
        } else {
            "start"
        });
        if continued {
            task["message"] = json!(instruction);
        } else if !extra.is_empty() {
            task["message"] = json!(extra.join("\n\n"));
        }
        claimed.push(task);
    }
    Ok(claimed)
}

/// La session d’un délégué s’est fermée : si sa tâche était en cours, elle n’aura pas de rapport. Elle passe
/// « interrompue », avec la raison, et l’interface qui tient la coordinatrice la reprend (`claim`).
pub fn session_closed(state: &AppState, conversation: &str) {
    let closer = closers(state).lock().ok().and_then(|mut closers| closers.remove(conversation));
    let Some(db) = state.try_space().and_then(|space| open(&space).ok()) else {
        return;
    };
    let coordinator = store::running_coordinator(&db, conversation).ok().flatten();
    let Some(coordinator) = coordinator else {
        return;
    };
    let changed = store::interrupt_conversation(&db, conversation, CLOSED_REASON).unwrap_or(0);
    if changed > 0 {
        if let (Some(closer), Ok(mut closers)) = (closer, closers(state).lock()) {
            closers.insert(conversation.to_owned(), closer);
        }
        state.emit("agent:tasks", json!({ "coordinator": coordinator }));
    }
}

pub(super) fn agent_name(state: &AppState, agent: &str) -> String {
    crate::agents::agent_roster::find(state, agent).ok().flatten().map_or_else(|| agent.to_owned(), |found| found.definition.name)
}

/// La mission part dans le fil de son agent (AP-46). Le fil garde ses droits et son harnais (`harness`) : une
/// coordinatrice sur un modèle secret n’y confie rien s’il est public.
pub(super) fn attach_thread(state: &AppState, id: &str, conversation: &str, harness: &Harness) -> AppResult<()> {
    let db = open(&state.space()?)?;
    let (coordinator, agent) = store::coordinator_and_agent(&db, id)?.ok_or_else(|| AppError::new("Cette tâche n’existe pas."))?;
    let agent = agent.ok_or_else(|| AppError::new("Cette tâche n’a pas d’agent : elle n’a pas de fil."))?;
    if crate::kernel::conversation_scope::scope_of(state, conversation).is_some() || is_delegate(&db, conversation)? {
        return Err(AppError::new("Cette conversation n’est pas le fil d’un agent."));
    }
    if let Some(refused) = coordinator_harness(state, &db, &coordinator).and_then(|known| public_after_secret(state, &known, harness)) {
        return Err(AppError::new(format!("La tâche ne part pas : {refused}")));
    }
    crate::agents::agent_roster::bind_delegate(state, conversation, &agent)?;
    store::set_conversation(&db, id, conversation, true)?;
    Ok(())
}

/// La conversation du délégué est créée : elle hérite du périmètre de la coordinatrice (module, fonctions, entrées
/// imposées), si bien que la confidentialité d’un agent de page vaut pour toute la chaîne.
pub fn attach(state: &AppState, id: &str, conversation: &str) -> AppResult<()> {
    let db = open(&state.space()?)?;
    let (coordinator, module, agent) = store::attachment(&db, id)?.ok_or_else(|| AppError::new("Cette tâche n’existe pas."))?;
    // L’agent qui mène la tâche tient la conversation dès maintenant, par le cœur (AP-22) : sa fiche borne le délégué
    // (skills, dossiers, capacités, permissions) même si la coquille ne l’a pas encore rattachée.
    if let Some(agent) = &agent {
        crate::agents::agent_roster::bind_delegate(state, conversation, agent)?;
    }
    store::set_conversation(&db, id, conversation, false)?;
    let app = state.app_db()?;
    // Tâche portée par un module : le délégué n’atteint que lui (le périmètre de la coordinatrice, s’il est déjà tenu
    // à ce module) ; sa session s’ouvre sur le modèle du module, vérifié par `agents.start`.
    let scope = match (module, app_db::agent_scope(&app, &coordinator)?) {
        (Some(module), Some(scope)) if scope.module == module => Some(scope),
        (Some(module), _) => Some(AgentScope { module, ..AgentScope::default() }),
        (None, scope) => scope,
    };
    if let Some(scope) = scope {
        app_db::set_agent_scope(&app, conversation, &scope)?;
    }
    Ok(())
}
