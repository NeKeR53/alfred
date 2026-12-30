//! Agents et délégation : les outils des modules `agent_*`, et l’agent qu’une page lance.

use super::*;

pub(super) fn tools(state: &AppState, conversation: &str) -> Vec<Value> {
    let mut list = Vec::new();
    list.extend(crate::agent_roster::tools());
    // Demande de mission et dossiers accordés (AP-16).
    list.extend(crate::agent_missions::tools());
    // Règles de travail d’un agent (AP-88).
    list.extend(crate::agent_rules::tools(state, conversation));
    list.extend(crate::agent_folders::tools());
    // Capacités d’Alfred (AP-14) : réunions, documents, recherche, notifications, tâches de fond.
    list.extend(crate::agent_capabilities::tools());
    // Ce que l’utilisateur fait dans l’application (AP-172).
    list.push(crate::agent_app::tool());
    // Décisions apprises (AP-91) : les lister et s’en servir ; Alfred corrige l’aiguilleur, un agent lui rend
    // une demande qui n’est pas pour lui.
    list.extend(crate::learned::tools());
    // Un seul fil par agent (AP-15) : l’agent demande une session neuve pour un sujet nouveau.
    list.extend(crate::agent_sessions::tools());
    list
}

/// Exécution des outils des modules `agent_*`, pour une conversation que rien ne borne. `None` : pas un des leurs.
pub(super) async fn call(state: &Shared, conversation: &str, name: &str, args: &Value) -> Option<AppResult<Value>> {
    // Apparence d’un agent (D-722) : à la demande, sans carte.
    if name == "set_agent_icon" {
        return Some(crate::agent_roster::look::set_agent_icon(state, args, true).await);
    }
    // Retirer ou rendre un agent (AP-165) : le travail en cours s’arrête d’abord.
    if name == "remove_agent" {
        return Some(crate::agent_roster::trash::remove_agent(state, conversation, args).await);
    }
    if name == "restore_agent" {
        return Some(crate::agent_roster::trash::restore_agent(state, args).await);
    }
    if let Some(result) = crate::agent_roster::call(state, conversation, name, args) {
        return Some(result);
    }
    if let Some(result) = crate::agent_missions::call(state, conversation, name, args).await {
        return Some(result);
    }
    if let Some(result) = crate::agent_rules::call(state, conversation, name, args) {
        return Some(result);
    }
    if let Some(result) = crate::agent_folders::call(state, conversation, name, args).await {
        return Some(result);
    }
    if name == crate::agent_app::TOOL {
        return Some(crate::agent_app::call(state, conversation, args).await);
    }
    if let Some(result) = crate::agent_capabilities::call(state, conversation, name, args).await {
        return Some(result);
    }
    if let Some(result) = crate::learned::call(state, conversation, name, args).await {
        return Some(result);
    }
    if let Some(result) = crate::agent_sessions::call(state, conversation, name, args) {
        return Some(result);
    }
    None
}

/// Fonction offerte à un agent lancé par une page : son nom, et les entrées que le modèle ne peut pas changer.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum OfferedFunction {
    Name(String),
    Fixed { name: String, input: serde_json::Map<String, Value> },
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
    let cwd = grant_agent(state, GrantRequest { subject, conversation, functions, folder, only: false }).await?;
    Ok(json!({ "cwd": cwd.to_string_lossy(), "autonomy": autonomy }))
}

/// Ce qu’un demandeur veut pour la conversation qu’il lance.
pub(crate) struct GrantRequest {
    pub subject: Subject,
    pub conversation: String,
    pub functions: Vec<OfferedFunction>,
    /// Dossier accordé au module, et sous-dossier.
    pub folder: Option<(String, Option<String>)>,
    /// Page agent : seules ces fonctions (`AgentScope::only`).
    pub only: bool,
}

/// Accords et périmètre d’une conversation lancée par une page ou une fonction ; rend le dossier de travail vérifié.
pub(crate) async fn grant_agent(state: &Shared, request: GrantRequest) -> AppResult<std::path::PathBuf> {
    let GrantRequest { subject, conversation, functions, folder, only } = request;
    // Le dossier est vérifié avant toute demande : un dossier non accordé n’a pas à déranger l’utilisateur.
    let cwd = match &folder {
        Some((id, sub)) => crate::folders::resolve_dir(state, &subject.module, id, sub.as_deref())?,
        None => state.space()?.root.join("modules").join(&subject.module),
    };
    if !cwd.is_dir() {
        return Err(AppError::new("Le dossier de travail de l’agent est introuvable."));
    }
    permissions::ensure(
        state,
        &subject,
        "agent",
        "un agent (une conversation qu’elle lance et dont elle lit la réponse)",
    )
    .await?;
    let mut scope = AgentScope { module: subject.module.clone(), only, ..AgentScope::default() };
    for offered in functions {
        let reference = offered.reference(&subject.module);
        let input = offered.input().cloned().map(Value::Object);
        let Some((module, name)) = reference.split_once('/') else {
            return Err(AppError::new(format!("Fonction invalide : « {reference} ».")));
        };
        if !crate::space::valid_id(module) || !crate::space::valid_id(name) {
            return Err(AppError::new(format!("Fonction invalide : « {reference} ».")));
        }
        if module != subject.module {
            permissions::ensure(state, &subject, &format!("function:{reference}"), &format!("la fonction {reference}"))
                .await?;
        }
        if let Some(input) = input {
            scope.inputs.insert(reference.clone(), input);
        }
        if !scope.functions.contains(&reference) {
            scope.functions.push(reference);
        }
    }
    let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
    app_db::set_agent_scope(&db, &conversation, &scope)?;
    Ok(crate::folders::plain(&cwd))
}

/// Entrée d’une fonction appelée par l’agent : les entrées imposées par le demandeur l’emportent sur les siennes.
pub(crate) fn with_fixed_input(scope: Option<&AgentScope>, reference: &str, input: Value) -> Value {
    let Some(fixed) = scope.and_then(|scope| scope.inputs.get(reference)).and_then(Value::as_object) else {
        return input;
    };
    let mut merged = match input {
        Value::Object(object) => object,
        _ => serde_json::Map::new(),
    };
    for (key, value) in fixed {
        merged.insert(key.clone(), value.clone());
    }
    Value::Object(merged)
}

/// Schéma d’entrée montré au modèle (`alfred api`) : sans les champs imposés, qu’il n’a pas à fournir.
pub(crate) fn without_fixed_fields(scope: Option<&AgentScope>, reference: &str, mut schema: Value) -> Value {
    let Some(fixed) = scope.and_then(|scope| scope.inputs.get(reference)).and_then(Value::as_object) else {
        return schema;
    };
    if let Some(properties) = schema.get_mut("properties").and_then(Value::as_object_mut) {
        for key in fixed.keys() {
            properties.remove(key);
        }
    }
    if let Some(required) = schema.get_mut("required").and_then(Value::as_array_mut) {
        required.retain(|name| name.as_str().is_none_or(|name| !fixed.contains_key(name)));
    }
    schema
}

pub async fn handle(state: &Shared, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if command != "frame.agents.authorize" {
        return None;
    }
    Some(authorize_agent(state, args).await)
}
