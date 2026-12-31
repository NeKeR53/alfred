//! La vérification d’une automatisation avant son enregistrement.

use super::*;

/// Ce qui empêche la fonction de partir, ou `None`.
pub(super) fn function_problem(kept: &dyn Runs, space: &Space, reference: &str) -> Option<String> {
    if crate::agents::api::parse(reference).is_some() {
        return kept.script_problem(space, reference);
    }
    let Some((module, function)) = reference.split_once('/').filter(|(m, f)| valid_id(m) && valid_id(f)) else {
        return Some(format!(
            "Fonction « module/fonction », ou script gardé d’un agent « <agent>/scripts/<nom>.ts », attendu : « {reference} »."
        ));
    };
    let Ok(manifest) = space.module(module) else {
        return Some(format!("Le module « {module} » n’existe pas dans l’espace de travail."));
    };
    if !manifest.functions.iter().any(|declared| declared.id == function) {
        return Some(format!("La fonction « {reference} » n’est pas déclarée dans son module."));
    }
    None
}

pub(super) fn check_input(input: &Value, step_index: usize, label: &str) -> AppResult<()> {
    let Some(object) = input.as_object() else {
        return Err(AppError::new(format!(
            "{label} : l’entrée doit être un objet JSON, par exemple {{}} ou {{ \"projet\": \"ACME\" }}."
        )));
    };
    if object.contains_key(EVENT_KEY) {
        return Err(AppError::new(format!(
            "{label} : la clé « {EVENT_KEY} » de l’entrée est réservée ; elle reçoit ce qu’apporte le déclencheur."
        )));
    }
    let mut found = Vec::new();
    references(input, &mut found);
    for reference in found {
        parse_reference(&reference, step_index).map_err(|error| AppError::new(format!("{label} : {}", error.message)))?;
    }
    Ok(())
}

/// Agent d’un script gardé : pourquoi il ne peut pas tourner (fiche inconnue ou illisible).
pub(super) fn page_problem(state: &AppState, space: &Space, automation: &Automation) -> Option<String> {
    let roster = state.port::<dyn crate::agents::api::Roster>();
    // Script gardé (AP-97) : la fiche de son agent doit se lire, ses droits en viennent.
    [automation.action.script_agent(), automation.trigger.source_agent()]
        .into_iter()
        .flatten()
        .filter(|agent| !crate::agents::api::built_in_id(agent))
        .find_map(|agent| roster.automation_problem(state, space, agent).ok().flatten())
}

/// Vérifie la définition contre l’espace ouvert.
pub(super) fn check(kept: &dyn Runs, space: &Space, automation: &Automation) -> AppResult<()> {
    if let Trigger::State { state, params, .. } = &automation.trigger {
        let declared = state.split_once('/').and_then(|(module, id)| {
            space.module(module).ok().and_then(|manifest| manifest.states.iter().find(|s| s.id == id).cloned())
        });
        let Some(declared) = declared else {
            return Err(AppError::new(format!("État inconnu : « {state} ». Choisissez un état déclaré par un module (« module/etat »).")));
        };
        if !(params.is_null() || params.is_object()) {
            return Err(AppError::new("Les paramètres de l’état sont un objet : { \"jql\": \"…\" }."));
        }
        if let Some(unknown) = params.as_object().and_then(|fields| fields.keys().find(|name| !declared.param_names().contains(&name.as_str()))) {
            return Err(AppError::new(format!("L’état « {state} » n’a pas de paramètre « {unknown} ».")));
        }
    }
    if let Trigger::Calendar(calendar) = &automation.trigger {
        calendar.check()?;
        if let Some(problem) = kept.script_problem(space, &calendar.source) {
            return Err(AppError::new(format!("Source d’agenda : {problem}")));
        }
    }
    if !valid_id(&automation.id) {
        return Err(AppError::new("Identifiant invalide : minuscules, chiffres et tirets uniquement."));
    }
    if automation.name.trim().is_empty() {
        return Err(AppError::new("Donnez un nom à l’automatisation."));
    }
    match &automation.action {
        Action::Steps { steps } => {
            if steps.is_empty() {
                return Err(AppError::new("Ajoutez au moins une étape."));
            }
            for (index, step) in steps.iter().enumerate() {
                let label = format!("Étape {}", index + 1);
                let kinds = usize::from(!step.function.is_empty())
                    + usize::from(step.capability.is_some())
                    + usize::from(step.ask.is_some());
                if kinds != 1 {
                    return Err(AppError::new(format!(
                        "{label} : choisissez une seule chose à lancer : une fonction, une capacité d’Alfred ou une question à l’utilisateur."
                    )));
                }
                if let Some(ask) = &step.ask {
                    check_ask(ask).map_err(|error| AppError::new(format!("{label} : {}", error.message)))?;
                } else if let Some(capability) = &step.capability {
                    check_capability(capability, &step.input, &label)?;
                } else if let Some(problem) = function_problem(kept, space, &step.function) {
                    return Err(AppError::new(format!("{label} : {problem}")));
                }
                check_input(&step.input, index, &label)?;
                if step.instance.is_some() && crate::agents::api::parse(&step.function).is_some() {
                    return Err(AppError::new(format!("{label} : un script gardé n’a pas de compte ; passez-le dans son entrée.")));
                }
                if step.instance.is_some() && step.function.is_empty() {
                    return Err(AppError::new(format!("{label} : un compte se choisit seulement pour une fonction.")));
                }
                if step.instance.as_deref().is_some_and(|instance| instance.trim().is_empty()) {
                    return Err(AppError::new(format!("{label} : compte vide ; choisissez un compte ou aucun.")));
                }
                if let Some(when) = &step.when {
                    parse_condition(when, index).map_err(|e| AppError::new(format!("{label} : {}", e.message)))?;
                }
                if let Some(stop) = &step.stop_if {
                    // Après l’étape : elle peut lire sa propre sortie.
                    parse_condition(stop, index + 1).map_err(|e| AppError::new(format!("{label} : {}", e.message)))?;
                }
            }
        }
        Action::Script { function, input } => {
            if let Some(problem) = function_problem(kept, space, function) {
                return Err(AppError::new(format!("Script : {problem}")));
            }
            check_input(input, 0, "Script")?;
        }
        Action::Agent { .. } | Action::Unreadable => {}
    }
    if let Some(reason) = launch::stop_reason(automation) {
        return Err(AppError::new(reason));
    }
    if let Some(owner) = &automation.owner {
        if !valid_id(owner) {
            return Err(AppError::new("Agent responsable inconnu : choisissez-en un dans la liste."));
        }
    }
    if let Some(condition) = &automation.supervision.exception_if {
        // Lue après le passage : elle peut lire toutes les étapes.
        let steps = match &automation.action {
            Action::Steps { steps } => steps.len(),
            _ => 1,
        };
        parse_condition(condition, steps).map_err(|error| AppError::new(format!("Condition d’exception : {}", error.message)))?;
    }
    automation.trigger.check()
}

/// Étape « Demander à l’utilisateur » (A-30) : les limites de la carte d’AP-3, vérifiées dès l’enregistrement pour
/// une valeur écrite telle quelle ; une référence se vérifie au passage.
pub(super) fn check_ask(ask: &StepAsk) -> AppResult<()> {
    use crate::automations::api::{MAX_CHOICES, MAX_LABEL, MAX_QUESTION, MAX_TITLE};
    let fixed = |text: &str| !is_reference(text.trim());
    if ask.question.trim().is_empty() {
        return Err(AppError::new("Écrivez la question à poser."));
    }
    if fixed(&ask.question) && ask.question.trim().chars().count() > MAX_QUESTION {
        return Err(AppError::new(format!("La question dépasse {MAX_QUESTION} caractères : la carte de la pastille se lit d’un coup d’œil.")));
    }
    let room = if ask.show.is_some() { MAX_CHOICES.min(2) } else { MAX_CHOICES };
    if ask.choices.is_empty() || ask.choices.len() > room {
        return Err(AppError::new(if ask.show.is_some() {
            format!("Donnez 1 ou {room} choix : « Montre-moi » prend la troisième place de la carte.")
        } else {
            format!("Donnez de 1 à {room} choix (« Créer », « Ignorer »).")
        }));
    }
    let mut seen = HashSet::new();
    for choice in &ask.choices {
        let choice = choice.trim();
        if choice.is_empty() || choice.chars().count() > MAX_LABEL {
            return Err(AppError::new(format!("Un choix tient en 1 à {MAX_LABEL} caractères : « {choice} ».")));
        }
        if !seen.insert(choice.to_lowercase()) {
            return Err(AppError::new(format!("Le choix « {choice} » est donné deux fois.")));
        }
    }
    if let Some(show) = &ask.show {
        if show.label.trim().is_empty() || show.body.trim().is_empty() {
            return Err(AppError::new("Le contenu à montrer a un titre et un texte."));
        }
        if fixed(&show.label) && show.label.trim().chars().count() > MAX_TITLE {
            return Err(AppError::new(format!("Le titre du contenu à montrer dépasse {MAX_TITLE} caractères.")));
        }
    }
    if !(1..=MAX_ASK_MINUTES).contains(&ask.max_minutes) {
        return Err(AppError::new(format!("L’attente de la réponse va de 1 à {MAX_ASK_MINUTES} minutes.")));
    }
    Ok(())
}

/// Consigne, durée, conversation et page d’un agent (action agentique ou étape agent).
pub(super) fn check_agent(instruction: &str, max_minutes: u32, conversation: Option<&str>, page: Option<&AgentPage>) -> AppResult<()> {
    if let Some(page) = page {
        if page.document.as_ref().is_some_and(|document| document.id.is_empty() || document.id.chars().count() > 200) {
            return Err(AppError::new("Document invalide : son identifiant va de 1 à 200 caractères."));
        }
        if page.document.is_some() && conversation.is_some() {
            return Err(AppError::new("Un document se choisit pour une conversation neuve : la conversation existante a déjà le sien."));
        }
    }
    if conversation.is_some_and(|id| id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')) {
        return Err(AppError::new("Conversation invalide : choisissez-en une dans la liste."));
    }
    if instruction.trim().is_empty() {
        return Err(AppError::new("Donnez sa consigne à l’agent."));
    }
    if instruction.chars().count() > 8000 {
        return Err(AppError::new("La consigne dépasse 8 000 caractères."));
    }
    if !(1..=MAX_AGENT_MINUTES).contains(&max_minutes) {
        return Err(AppError::new(format!("La durée maximale va de 1 à {MAX_AGENT_MINUTES} minutes.")));
    }
    Ok(())
}

/// Capacité d’Alfred d’une étape (A-22) : connue, avec ses champs requis, sans champ qu’elle ne prend pas.
pub(super) fn check_capability(capability: &str, input: &Value, label: &str) -> AppResult<()> {
    let Some((_, allowed, required)) = CAPABILITIES.iter().find(|(id, _, _)| *id == capability) else {
        let known = CAPABILITIES.iter().map(|(id, _, _)| *id).collect::<Vec<_>>().join(", ");
        return Err(AppError::new(format!("{label} : capacité inconnue : « {capability} ». Capacités possibles : {known}.")));
    };
    let Some(fields) = input.as_object() else { return Ok(()) };
    if let Some(missing) = required.iter().find(|name| fields.get(**name).is_none_or(|value| value.is_null() || value == "")) {
        return Err(AppError::new(format!("{label} : {capability} demande « {missing} » dans son entrée.")));
    }
    if let Some(unknown) = fields.keys().find(|name| !allowed.contains(&name.as_str())) {
        return Err(AppError::new(format!(
            "{label} : {capability} ne prend pas « {unknown} ». Champs possibles : {}.",
            allowed.join(", ")
        )));
    }
    // Une valeur écrite telle quelle se vérifie dès l’enregistrement ; une référence, au passage.
    if capability == "shell.notify" {
        if let Some(tone) = fields.get("tone").and_then(Value::as_str).filter(|tone| !is_reference(tone)) {
            if !["info", "success", "warning", "error"].contains(&tone) {
                return Err(AppError::new(format!("{label} : ton inconnu : info, success, warning ou error.")));
            }
        }
        if fields.get("title").and_then(Value::as_str).is_some_and(|title| !is_reference(title) && title.chars().count() > 120) {
            return Err(AppError::new(format!("{label} : le titre de la notification dépasse 120 caractères.")));
        }
    }
    if capability == "ai.oneShot" && fields.get("schema").is_some_and(|schema| !schema.is_object() && !schema.as_str().is_some_and(is_reference)) {
        return Err(AppError::new(format!("{label} : le schéma de ai.oneShot est un objet JSON Schema.")));
    }
    Ok(())
}
