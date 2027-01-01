//! Agents et délégation : les outils des modules `agent_*`, et l’agent qu’une page lance.

use serde_json::{json, Value};
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::state::AppState;
use crate::accounts::permissions::Subject;
use super::family::Shared;
use crate::space::api::OfferedFunction;

pub(super) fn tools(state: &AppState, conversation: &str) -> Vec<Value> {
    let mut list = Vec::new();
    list.extend(crate::agents::agent_roster::tools());
    // Demande de mission et dossiers accordés (AP-16).
    list.extend(crate::agents::agent_missions::tools());
    // Règles de travail d’un agent (AP-88).
    list.extend(crate::agents::agent_rules::tools(state, conversation));
    list.extend(crate::agents::agent_folders::tools());
    // Capacités d’Alfred (AP-14) : réunions, documents, recherche, notifications, tâches de fond.
    list.extend(crate::agents::agent_capabilities::tools());
    // Ce que l’utilisateur fait dans l’application (AP-172).
    list.push(crate::entry::agent_app::tool());
    // Décisions apprises (AP-91) : les lister et s’en servir ; Alfred corrige l’aiguilleur, un agent lui rend
    // une demande qui n’est pas pour lui.
    list.extend(crate::ai::learned::tools());
    // Un seul fil par agent (AP-15) : l’agent demande une session neuve pour un sujet nouveau.
    list.extend(crate::agents::agent_sessions::tools());
    list
}

/// Exécution des outils des modules `agent_*`, pour une conversation que rien ne borne. `None` : pas un des leurs.
pub(super) async fn call(state: &Shared, conversation: &str, name: &str, args: &Value) -> Option<AppResult<Value>> {
    // Apparence d’un agent (D-722) : à la demande, sans carte.
    if name == "set_agent_icon" {
        return Some(crate::agents::agent_roster::look::set_agent_icon(state, args, true).await);
    }
    // Retirer ou rendre un agent (AP-165) : le travail en cours s’arrête d’abord.
    if name == "remove_agent" {
        return Some(crate::agents::agent_roster::trash::remove_agent(state, conversation, args).await);
    }
    if name == "restore_agent" {
        return Some(crate::agents::agent_roster::trash::restore_agent(state, args).await);
    }
    if let Some(result) = crate::agents::agent_roster::call(state, conversation, name, args) {
        return Some(result);
    }
    if let Some(result) = crate::agents::agent_missions::call(state, conversation, name, args).await {
        return Some(result);
    }
    if let Some(result) = crate::agents::agent_rules::call(state, conversation, name, args) {
        return Some(result);
    }
    if let Some(result) = crate::agents::agent_folders::call(state, conversation, name, args).await {
        return Some(result);
    }
    if name == crate::entry::agent_app::TOOL {
        return Some(crate::entry::agent_app::call(state, conversation, args).await);
    }
    if let Some(result) = crate::agents::agent_capabilities::call(state, conversation, name, args).await {
        return Some(result);
    }
    if let Some(result) = crate::ai::learned::call(state, conversation, name, args).await {
        return Some(result);
    }
    if let Some(result) = crate::agents::agent_sessions::call(state, conversation, name, args) {
        return Some(result);
    }
    None
}

/// Mode d’un agent lancé par une page : `complet` (sans aucune demande) ou `espace-de-travail` (seulement dans son
/// dossier de travail, sans demande ; ce qui en sort est refusé). Traduit en autonomie des harnais.
pub(super) fn page_autonomy(mode: Option<&str>) -> AppResult<&'static str> {
    match mode.unwrap_or("espace-de-travail") {
        "complet" => Ok("auto"),
        "espace-de-travail" => Ok("workspace"),
        other => Err(AppError::new(format!(
            "Mode d’agent inconnu : « {other} ». Les modes sont « complet » et « espace-de-travail »."
        ))),
    }
}

/// `frame.agents.authorize` : une page (ou les fonctions d’un module) veut lancer un agent. L’utilisateur l’accorde
/// une fois pour ce demandeur, puis chaque fonction d’un autre module offerte comme outil passe par son propre
/// accord. Le périmètre de la conversation est ensuite fixé : fonctions et entrées imposées, dossier de travail
/// (un dossier accordé au module, sinon le dossier du module dans l’espace) et mode. Rend `{ cwd, autonomy }`.
async fn authorize_agent(state: &Shared, args: &Value) -> AppResult<Value> {
    let subject: Subject = arg(args, "subject")?;
    let conversation: String = arg(args, "conversation")?;
    let functions: Vec<OfferedFunction> = opt_arg(args, "functions")?.unwrap_or_default();
    let autonomy = page_autonomy(opt_arg::<String>(args, "mode")?.as_deref())?;
    let folder: Option<Value> = opt_arg(args, "folder")?;
    let folder = match &folder {
        Some(folder) => {
            let id = folder["id"].as_str().ok_or_else(|| AppError::new("Le dossier de l’agent demande son `id`."))?;
            Some((id.to_string(), folder["path"].as_str().map(str::to_string)))
        }
        None => None,
    };
    let cwd = crate::agents::agent_pages::grant_agent(state, crate::agents::agent_pages::GrantRequest { subject, conversation, functions, folder, only: false }).await?;
    Ok(json!({ "cwd": cwd.to_string_lossy(), "autonomy": autonomy }))
}

pub async fn handle(state: &Shared, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if command != "frame.agents.authorize" {
        return None;
    }
    Some(authorize_agent(state, args).await)
}
