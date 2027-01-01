//! La fin d’une tâche : son contrat de retour, ses dépendantes, la lecture de son rapport, la fin d’un passage.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::status::{SUMMARY_CHARS, REPORT_PAGE, ANSWER_CHARS, STATUSES, ENDED_WITH_PASSAGE, ENDED_WITH_DELEGATE};
use super::stopping::{end_passage_tasks, settle_dependents};
use super::batch::{open_passages, kept_result};
use crate::agents::adapters::delegation_store::open;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;
use crate::kernel::Base;
use crate::agents::adapters::delegation_store as store;
use crate::agents::adapters::folder_files as files;

/// Fin d’un passage d’automatisation (AP-25), quelle que soit son issue : ses tâches encore au travail s’arrêtent,
/// comme par `stop_task`. Rend le nombre de tâches arrêtées.
pub fn passage_ended(state: &AppState, conversation: &str) -> usize {
    if let Ok(mut open) = open_passages().lock() {
        open.remove(conversation);
    }
    let Some(db) = state.try_space().and_then(|space| open(&space).ok()) else { return 0 };
    let stopped = end_passage_tasks(&db, conversation, ENDED_WITH_PASSAGE).unwrap_or(0);
    state.emit("agent:tasks", json!({ "coordinator": conversation }));
    stopped
}

/// Fin de la tâche d’un délégué : ce qu’il a confié et qui travaille encore s’arrête.
pub(super) fn delegate_ended(state: &AppState, db: &Base, conversation: &str) -> AppResult<()> {
    if let Ok(mut open) = open_passages().lock() {
        open.remove(conversation);
    }
    if end_passage_tasks(db, conversation, ENDED_WITH_DELEGATE)? > 0 {
        state.emit("agent:tasks", json!({ "coordinator": conversation }));
    }
    Ok(())
}

/// Contrat de retour d’un délégué, vérifié : statut connu, résumé borné, livrables relatifs et présents dans son
/// dossier.
pub(super) fn checked_contract(cwd: &Path, report: &Value) -> (String, String, Vec<String>, Vec<String>) {
    let status = report["status"].as_str().filter(|status| STATUSES.contains(status)).unwrap_or("failed").to_owned();
    let summary: String = report["summary"]
        .as_str()
        .unwrap_or("Le délégué n’a pas rendu de résumé.")
        .chars()
        .take(SUMMARY_CHARS)
        .collect();
    let artifacts = report["artifacts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|path| crate::accounts::api::resolve(cwd, path).is_ok_and(|full| files::is_there(&full)))
        .map(str::to_owned)
        .take(100)
        .collect();
    let questions = report["questions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|question| question.chars().take(1000).collect())
        .take(20)
        .collect();
    (status, summary, artifacts, questions)
}

/// La réponse d’un délégué sans le bloc de contrat qui la finit, bornée ; vide : elle ne dit que le contrat. Rend aussi
/// s’il en reste à lire.
pub(super) fn answer_of(full: &str) -> (String, bool) {
    let text = full.trim();
    let block = ["```alfred-report", "```json"].iter().filter_map(|fence| text.rfind(fence)).max();
    let answer = match block {
        Some(start) if text[start + 3..].trim_end().strip_suffix("```").is_some_and(|inside| !inside.contains("```") && inside.contains("\"status\"")) => text[..start].trim_end(),
        _ => text,
    };
    match answer.char_indices().nth(ANSWER_CHARS) {
        Some((end, _)) => (answer[..end].to_string(), true),
        None => (answer.to_string(), false),
    }
}

/// Le tour qui a confié cette tâche (AP-182).
pub(crate) fn asked_in(state: &AppState, id: &str) -> Option<String> {
    store::asked_in(&open(&state.space().ok()?).ok()?, id).ok().flatten()
}

/// Le titre d’une tâche.
pub fn key_of(state: &AppState, id: &str) -> Option<String> {
    store::key_of(&open(&state.space().ok()?).ok()?, id).ok()
}

/// Un délégué a fini son tour : son contrat est gardé, ses dépendants partent ou sont annulés. Rend le message à
/// déposer dans la coordinatrice. Une tâche qui ne travaille plus (arrêtée par la coordinatrice, ou avec elle) garde
/// son statut : le rapport est ignoré (`ignored`) et la coordinatrice n’est pas relancée.
pub fn report(state: &AppState, id: &str, contract: &Value, full: &str) -> AppResult<Value> {
    let db = open(&state.space()?)?;
    let store::Reported { coordinator, key, cwd, status: current, module, agent, passage, since } =
        store::reported(&db, id)?.ok_or_else(|| AppError::new("Cette tâche n’existe pas."))?;
    let conversation = store::delegate_conversation(&db, id)?;
    // Ce que ce délégué a confié finit avec lui : plus personne n’en lirait le rapport.
    if let Some(conversation) = &conversation {
        delegate_ended(state, &db, conversation)?;
    }
    if current != "running" && current != "interrupted" {
        return Ok(json!({ "coordinator": coordinator, "ignored": true, "status": current }));
    }
    let root = files::real_path(Path::new(&cwd)).unwrap_or_else(|_| PathBuf::from(&cwd));
    let (status, summary, artifacts, questions) = checked_contract(&root, contract);
    store::keep_report(&db, id, &status, &summary, full, &serde_json::to_string(&artifacts)?, &serde_json::to_string(&questions)?)?;
    settle_dependents(&db, &coordinator)?;
    state.emit("agent:tasks", json!({ "coordinator": coordinator }));
    // Module secret et coordinatrice sur un modèle public : le statut seul, le résultat reste chez le délégué.
    let kept = kept_result(state, &coordinator, module.as_deref());
    let mut message = format!("Rapport de la tâche déléguée « {key} » : {status}.\n\n{}", kept.as_deref().unwrap_or(&summary));
    // Compte rendu d’une mission confiée à un autre agent (AP-8), par Alfred ou par un agent : une ligne repliée dans
    // le fil de qui l’a confiée (AP-16). Le délégué d’un agent à fiche (lui-même, AP-22) n’en laisse pas.
    let from = crate::agents::agent_roster::agent_of(state, &coordinator);
    if let Some(agent) = agent.as_deref().filter(|agent| *agent != crate::agents::agent_roster::ALFRED && **agent != from) {
        let text = format!("« {key} » : {status}.\n{}", kept.as_deref().unwrap_or(&summary));
        crate::agents::agent_traces::record(state, crate::agents::agent_traces::Kind::MissionReport, agent, &from, &text);
    }
    // La réponse entière part avec le rapport (AP-54) : sans elle, la coordinatrice ne saurait dire que « c’est fait ».
    let (answer, cut) = answer_of(full);
    let answered = kept.is_none() && !answer.is_empty() && answer != summary;
    if answered {
        message.push_str(&format!("\n\nRéponse entière du délégué :\n<reponse>\n{answer}\n</reponse>"));
        if cut {
            message.push_str(&format!("\nLa suite se lit avec `read_report` (identifiant {id})."));
        }
    }
    if !artifacts.is_empty() && kept.is_none() {
        message.push_str(&format!("\n\nLivrables (dans {cwd}) : {}", artifacts.join(", ")));
    }
    if !questions.is_empty() && kept.is_none() {
        message.push_str(&format!("\n\nQuestions :\n- {}", questions.join("\n- ")));
    }
    let remaining = store::remaining_count(&db, &coordinator)?;
    message.push_str(&format!("\n\nTâches encore en cours ou en attente : {remaining}."));
    if kept.is_none() && !answered && !full.trim().is_empty() {
        message.push_str(&format!(" `read_report` lit le rapport complet (identifiant {id})."));
    }
    if answered && remaining == 0 {
        message.push_str("\n\nRéponds maintenant à la demande de l’utilisateur, avec le contenu lui-même : s’il a demandé une liste, donne toute la liste. Ne dis pas seulement que c’est fait et ne renvoie pas au fil de l’agent. Si la demande est vocale, marque ta phrase à dire `<say>…</say>`.");
    }
    // Passage d’automatisation (AP-25) ou délégué : il attend ses tâches dans son tour (`task_status` avec `wait`) ;
    // un message le relancerait après sa fin.
    if passage.is_some() {
        return Ok(json!({ "coordinator": coordinator, "status": status }));
    }
    // `since` : la coquille retrouve la demande qui a confié la tâche, dite ou écrite (AP-134).
    Ok(json!({ "coordinator": coordinator, "message": message, "status": status, "since": since }))
}

/// Une mission déjà rendue a une suite (retour d’un sous-agent ou d’une commande de fond, suivi perdu, AP-151) : le
/// message à déposer dans la coordinatrice, avec ce qu’un module secret n’y laisse pas entrer.
pub fn follow_up(state: &AppState, id: &str, text: &str) -> AppResult<Value> {
    let db = open(&state.space()?)?;
    let (coordinator, key, module, since) = store::followed_up(&db, id)?.ok_or_else(|| AppError::new("Cette tâche n’existe pas."))?;
    let answer = match kept_result(state, &coordinator, module.as_deref()) {
        Some(kept) => kept,
        None => format!("<reponse>\n{}\n</reponse>", answer_of(text).0),
    };
    let message = format!(
        "Suite de la mission « {key} », après son premier rapport :\n\n{answer}\n\nDis à l’utilisateur ce qui est nouveau, avec le contenu lui-même. Si la demande est vocale, marque ta phrase à dire `<say>…</say>`."
    );
    Ok(json!({ "coordinator": coordinator, "message": message, "since": since }))
}

/// Rapport complet d’une tâche, par pages de 4 000 caractères.
pub fn read_report(state: &AppState, coordinator: &str, id: &str, page: usize) -> AppResult<Value> {
    let db = open(&state.space()?)?;
    let (report, module) =
        store::report_of(&db, coordinator, id)?.ok_or_else(|| AppError::new("Cette tâche n’appartient pas à cette conversation."))?;
    if let (Some(module), Some(_)) = (&module, kept_result(state, coordinator, module.as_deref())) {
        return Err(crate::ai::api::refused(
            module,
            crate::kernel::i18n::fr("cette conversation tourne sur un modèle public, son rapport reste dans la conversation du délégué."),
        ));
    }
    let text: Vec<char> = report.unwrap_or_default().chars().collect();
    let pages = text.len().div_ceil(REPORT_PAGE).max(1);
    let start = page.min(pages - 1) * REPORT_PAGE;
    Ok(json!({
        "page": page.min(pages - 1),
        "pages": pages,
        "text": text[start..(start + REPORT_PAGE).min(text.len())].iter().collect::<String>(),
    }))
}
