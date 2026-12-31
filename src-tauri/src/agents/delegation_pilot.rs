//! La coordinatrice pilote ses délégués : relancer, compléter, arrêter, archiver, et leur état.

use super::*;

/// Statut, conversation et archivage d’une tâche de la coordinatrice ; une autre coordinatrice n’y touche pas.
pub(super) fn owned_task(state: &AppState, db: &Connection, coordinator: &str, id: &str) -> AppResult<(String, Option<String>, bool)> {
    let (status, conversation, archived) =
        store::owned(db, coordinator, id)?.ok_or_else(|| AppError::new("Cette tâche n’appartient pas à cette conversation."))?;
    let archived = archived != 0 || conversation.as_deref().is_some_and(|conversation| conversation_archived(state, conversation));
    Ok((status, conversation, archived))
}

/// La conversation a-t-elle été archivée (par l’utilisateur ou par la coordinatrice) ?
pub(super) fn conversation_archived(state: &AppState, conversation: &str) -> bool {
    state.app_db.lock().ok().is_some_and(|db| store::conversation_archived(&db, conversation))
}

/// Précision de la coordinatrice, ajoutée à l’objectif gardé de la tâche.
pub(super) fn precision(text: &str) -> String {
    format!("Précision de la coordinatrice : {text}")
}

/// Question de la coordinatrice : le délégué y répond toujours, dans son rapport. Sans cette consigne, il appliquait
/// la question comme une précision, sans réponse, et la coordinatrice la reposait en boucle.
pub(super) fn question(text: &str) -> String {
    format!("Question de la coordinatrice : {text}\nRéponds-y dans le `summary` de ton rapport, même si ta tâche est déjà faite.")
}

pub(super) const WAIT_FOR_IT: &str = "Personne ne te relancera : attends la tâche par `alfred task_status --wait 90`, à répéter jusqu’à sa fin.";

/// Cette coordinatrice attend-elle ses tâches dans son tour (passage d’automatisation, délégué) ?
pub(super) fn waits(state: &AppState, conversation: &str) -> bool {
    passage_of(crate::kernel::conversation_scope::scope_of(state, conversation).as_ref()).is_some() || is_delegate_conversation(state, conversation)
}

pub(super) fn checked_instruction(text: Option<&str>) -> AppResult<Option<&str>> {
    match text.map(str::trim) {
        Some("") | None => Ok(None),
        Some(text) if text.len() > 20_000 => Err(AppError::new("La consigne est trop longue.")),
        Some(text) => Ok(Some(text)),
    }
}

/// Relance une tâche qui ne travaille plus (finie, réussie ou non, arrêtée ou interrompue), avec une consigne
/// facultative, ajoutée à son objectif. Par défaut, le délégué reprend dans sa conversation : il garde son contexte et
/// sa session de CLI, et reçoit la consigne. `fresh` (ou une tâche jamais partie) la relance dans une conversation
/// neuve, avec l’objectif complet. Une conversation archivée ne se reprend pas : l’archivage est une décision de
/// l’utilisateur ou de la coordinatrice, qu’un agent ne défait pas en silence ; `fresh` reste possible.
/// Elle repart avec le harnais que la coordinatrice a au moment de la relance, sauf ce que la tâche précise (`claim`).
pub fn relaunch(state: &AppState, coordinator: &str, id: &str, extra: Option<&str>, fresh: bool) -> AppResult<Value> {
    let db = open(&state.space()?)?;
    let extra = checked_instruction(extra)?;
    let (status, conversation, archived) = owned_task(state, &db, coordinator, id)?;
    if WORKING.contains(&status.as_str()) && status != "interrupted" {
        return Err(AppError::new(
            "Cette tâche travaille encore (ou attend de partir) : complète-la avec `add_to_task`, ou arrête-la avec `stop_task`.",
        ));
    }
    let in_place = !fresh && conversation.is_some();
    let thread = store::in_thread(&db, id)?;
    if in_place && archived {
        return Err(AppError::new(
            "La conversation de ce délégué est archivée : relance la tâche avec `fresh: true`, dans une conversation neuve.",
        ));
    }
    let messages: Vec<Action> = actions_of(&db, id)?.into_iter().filter(|action| action.kind != "message").collect();
    set_actions(&db, id, &messages)?;
    store::relaunch_task(&db, coordinator, id, extra.as_deref(), in_place)?;
    // Elle suit désormais le tour qui la relance (AP-182).
    state.port::<dyn crate::kernel::contracts::user::Exchanges>().mission_asked_again(state, coordinator, id);
    state.emit("agent:tasks", json!({ "coordinator": coordinator }));
    state.port::<dyn crate::kernel::contracts::user::Activity>().entrusted(coordinator);
    Ok(json!({
        "relaunched": id,
        "conversation": if in_place || thread { "same" } else { "new" },
        "next": if waits(state, coordinator) { WAIT_FOR_IT } else { "Termine ton tour : Alfred te relance avec le rapport de la tâche." },
    }))
}

/// Complète la tâche d’un délégué : la précision rejoint son objectif. S’il travaille, elle part aussi dans sa
/// conversation (glissée dans sa réponse si son agent le sait, sinon à la suite) ; la tâche reste en cours et rend un
/// seul rapport. Une tâche pas encore partie la reçoit avec son objectif. Une tâche finie se relance.
/// `asked` en fait une question : le délégué y répond dans son rapport. Elle ne change pas l’objectif d’un délégué
/// au travail : une relance `fresh` ne la reposerait pas.
pub fn add_to_task(state: &AppState, coordinator: &str, id: &str, text: &str, asked: bool) -> AppResult<Value> {
    let db = open(&state.space()?)?;
    let text = checked_instruction(Some(text))?.ok_or_else(|| AppError::new("La précision est vide."))?;
    let (status, conversation, _) = owned_task(state, &db, coordinator, id)?;
    if !WORKING.contains(&status.as_str()) {
        return Err(AppError::new(
            "Cette tâche est finie : relance-la avec `relaunch_task` et ta consigne (`instruction`).",
        ));
    }
    let live = conversation.is_some() && (status == "running" || status == "interrupted");
    let message = if asked { question(text) } else { precision(text) };
    if !(asked && live) {
        store::extend_goal(&db, coordinator, id, &message)?;
    }
    state.port::<dyn crate::kernel::contracts::user::Exchanges>().mission_asked_again(state, coordinator, id);
    if live {
        push_action(&db, id, Action { kind: "message".into(), text: Some(message) })?;
        state.emit("agent:tasks", json!({ "coordinator": coordinator }));
    }
    Ok(json!({
        "added": id,
        "delivered": if live { "conversation" } else { "goal" },
        "next": if live {
            "La précision part dans la conversation du délégué ; sa tâche reste en cours et rend un seul rapport."
        } else {
            "La précision rejoint l’objectif : le délégué la recevra à son départ."
        },
    }))
}

/// Arrête la tâche d’un délégué qui travaille ou attend de partir : elle passe « annulée » (« Arrêtée par la
/// coordinatrice »), ses dépendants sont annulés comme après un échec, et son tour est interrompu. Le rapport de ce
/// tour annulé est ignoré (`report`) : la coordinatrice n’est pas relancée. Rend `false` si la tâche ne travaillait
/// pas (`None`), sinon les clés des dépendants annulés.
pub(super) fn stop_one(db: &Connection, coordinator: &str, id: &str) -> AppResult<Option<Vec<String>>> {
    let (status, conversation, thread) = store::stoppable(db, coordinator, id)?;
    if !WORKING.contains(&status.as_str()) {
        return Ok(None);
    }
    store::cancel_task(db, coordinator, id, STOPPED_BY_COORDINATOR)?;
    // Ses précisions en attente n’ont plus d’objet ; son tour en cours s’arrête.
    let mut actions: Vec<Action> = actions_of(db, id)?.into_iter().filter(|action| action.kind != "message").collect();
    if (status == "running" || (thread && status == "interrupted")) && conversation.is_some() {
        actions.push(Action { kind: "stop".into(), text: None });
    }
    set_actions(db, id, &actions)?;
    // Un délégué arrêté emporte ce qu’il a confié.
    if let (false, Some(conversation)) = (thread, &conversation) {
        end_passage_tasks(db, conversation, ENDED_WITH_DELEGATE)?;
    }
    Ok(Some(settle_dependents(db, coordinator)?))
}

/// Tâches en cours que mène `agent` (AP-165) : coordinatrice, identifiant, titre.
pub(crate) fn working_for(state: &AppState, agent: &str) -> AppResult<Vec<(String, String, String)>> {
    let db = open(&state.space()?)?;
    let rows = store::tasks_of_agent(&db, agent)?;
    Ok(rows.into_iter().filter(|row| WORKING.contains(&row.3.as_str())).map(|row| (row.0, row.1, row.2)).collect())
}

pub fn stop_task(state: &AppState, coordinator: &str, id: &str) -> AppResult<Value> {
    let db = open(&state.space()?)?;
    owned_task(state, &db, coordinator, id)?;
    let cancelled = stop_one(&db, coordinator, id)?
        .ok_or_else(|| AppError::new("Cette tâche ne travaille pas : il n’y a rien à arrêter."))?;
    state.emit("agent:tasks", json!({ "coordinator": coordinator }));
    Ok(json!({
        "stopped": id,
        "status": "cancelled",
        "cancelledDependents": cancelled,
        "next": "La tâche est arrêtée ; aucun rapport ne suivra. `relaunch_task` la relance.",
    }))
}

/// Archive la conversation d’un délégué, après l’avoir arrêté s’il travaillait. La tâche reste lisible dans
/// `task_status` (`archived`).
pub fn archive_task(state: &AppState, coordinator: &str, id: &str) -> AppResult<Value> {
    let db = open(&state.space()?)?;
    let (_, conversation, _) = owned_task(state, &db, coordinator, id)?;
    let stopped = stop_one(&db, coordinator, id)?;
    store::mark_archived(&db, id)?;
    // Le fil d’un agent ne s’archive jamais : seule la tâche est rangée (AP-46).
    let thread = store::in_thread(&db, id)?;
    if conversation.is_some() && !thread {
        push_action(&db, id, Action { kind: "archive".into(), text: None })?;
    }
    state.emit("agent:tasks", json!({ "coordinator": coordinator }));
    Ok(json!({
        "archived": id,
        "stopped": stopped.is_some(),
        "cancelledDependents": stopped.unwrap_or_default(),
        "next": if thread { "La tâche est rangée ; le fil de l’agent reste ouvert. `relaunch_task` avec `fresh: true` la relance." } else { "La conversation du délégué est archivée ; la tâche reste dans `task_status`. `relaunch_task` avec `fresh: true` la relance." },
    }))
}

/// Tâches de la coordinatrice pour `task_status`, avec l’archivage des conversations de leurs délégués.
pub(super) fn status_of_tasks(state: &AppState, coordinator: &str) -> AppResult<Vec<Value>> {
    let mut tasks = masked(state, coordinator, tasks_of(&open(&state.space()?)?, coordinator)?);
    for task in &mut tasks {
        if task["archived"] != true && task["conversation"].as_str().is_some_and(|conversation| conversation_archived(state, conversation)) {
            task["archived"] = json!(true);
        }
    }
    Ok(tasks)
}

/// Une précision livrée trop tard (le tour du délégué venait de finir) revient dans la tâche : `claim` la livre à
/// la reprise, ou relance le délégué dans sa conversation si la tâche est finie.
pub fn defer(state: &AppState, id: &str, text: &str) -> AppResult<()> {
    let db = open(&state.space()?)?;
    let coordinator = store::coordinator_of_task(&db, id)?;
    push_action(&db, id, Action { kind: "message".into(), text: Some(text.to_owned()) })?;
    state.emit("agent:tasks", json!({ "coordinator": coordinator }));
    Ok(())
}

/// Ce qu’un arrêt a coupé : les conversations de délégués à interrompre, et les tours à couper dans les fils (`turn` :
/// début de l’identifiant). `tasks` : toutes les tâches de la chaîne, dont un compte rendu tardif ne relance personne.
#[derive(Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stopped {
    pub running: Vec<String>,
    pub turns: Vec<StoppedTurn>,
    pub tasks: Vec<String>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct StoppedTurn {
    pub conversation: String,
    pub turn: String,
}

/// La coordinatrice est arrêtée ou archivée (AP-80) : tout ce qu’elle a confié s’arrête avec elle, et ce que ses
/// missions ont confié à leur tour. Une mission peut avoir rendu son compte rendu et laisser un délégué au travail : la
/// chaîne se suit donc aussi par les tâches finies. Ne sont pas touchés : les passages d’automatisation, et ce que
/// l’utilisateur a demandé lui-même à un agent dans son fil (AP-46).
pub fn stop(state: &AppState, coordinator: &str) -> AppResult<Stopped> {
    let mut db = open(&state.space()?)?;
    let db = db.transaction()?;
    let known = store::chain_tasks(&db, WORKING)?;
    let mut stopped = Stopped::default();
    let mut chain: Vec<&store::Known> = known.iter().filter(|task| task.coordinator == coordinator).collect();
    let mut seen: HashSet<&str> = chain.iter().map(|task| task.id.as_str()).collect();
    while let Some(task) = chain.pop() {
        // Les tours que cette tâche a ouverts : son compte rendu chez sa coordinatrice, sa mission dans un fil.
        let mut opened = vec![StoppedTurn { conversation: task.coordinator.clone(), turn: format!("task:{}:", task.id) }];
        if let (true, Some(thread)) = (task.thread, &task.conversation) {
            opened.push(StoppedTurn { conversation: thread.clone(), turn: format!("mission-{}:", task.id) });
        }
        for next in &known {
            let asked = |turn: &StoppedTurn| {
                next.coordinator == turn.conversation && next.asked_in.as_deref().is_some_and(|id| id.starts_with(&turn.turn))
            };
            // Ce qu’un délégué a confié à son tour.
            let entrusted = !task.thread && task.conversation.as_deref() == Some(next.coordinator.as_str());
            if !seen.contains(next.id.as_str()) && (entrusted || opened.iter().any(asked)) {
                seen.insert(&next.id);
                chain.push(next);
            }
        }
        if task.working {
            stop_one(&db, &task.coordinator, &task.id)?;
        }
        if let (true, false, Some(conversation)) = (task.running, task.thread, &task.conversation) {
            stopped.running.push(conversation.clone());
        }
        stopped.turns.append(&mut opened);
        stopped.tasks.push(task.id.clone());
    }
    db.commit()?;
    state.emit("agent:tasks", json!({ "coordinator": coordinator }));
    Ok(stopped)
}
