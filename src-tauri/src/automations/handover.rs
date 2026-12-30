//! Les automatisations d’un agent qu’on retire (AP-165) : celles qui dépendent de lui, leur passage au repreneur ou leur
//! mise en pause, et leur retour s’il est restauré. Jamais supprimées.

use super::*;

/// Une automatisation qui dépend d’un agent, et pourquoi.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Dependency {
    pub id: String,
    pub name: String,
    pub active: bool,
    pub continuous: bool,
    /// `owner` : il en répond ; `script` : elle lance un script de son carnet ; `launch` : son script le lance ;
    /// `card` : sa fiche la nomme.
    pub because: Vec<&'static str>,
}

/// Ce qu’un retrait change sur une automatisation, et de quoi le défaire.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Moved {
    pub id: String,
    pub name: String,
    before: Value,
    after: Value,
}

fn row(automation: &Automation) -> Value {
    json!({ "enabled": automation.enabled, "owner": automation.owner, "action": automation.action, "trigger": automation.trigger })
}

fn references(action: &Action) -> Vec<&str> {
    match action {
        Action::Steps { steps } => steps.iter().map(|step| step.function.as_str()).collect(),
        Action::Script { function, .. } => vec![function.as_str()],
        Action::Agent { .. } | Action::Unreadable => Vec::new(),
    }
}

/// Le code d’un script nomme-t-il cet agent dans `launch` ?
fn launches(code: &str, agent: &str) -> bool {
    let compact: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    ['"', '\'', '`'].iter().any(|quote| {
        let value = format!("{quote}{agent}{quote}");
        ["agent:", "\"agent\":", "'agent':"].iter().any(|key| compact.contains(&format!("{key}{value}")))
    })
}

/// Automatisations de l’espace qui dépendent de `agent` ; `card` : celles que nomme sa fiche.
pub fn dependencies(state: &AppState, space: &Space, agent: &str, card: &[String]) -> AppResult<Vec<Dependency>> {
    let owners = supervision::trigger_owners(state);
    let all = load_all(&*lock_db(state)?, &space_key(space))?;
    let script = format!("{agent}/scripts/");
    Ok(all
        .into_iter()
        .filter_map(|automation| {
            let mut because = Vec::new();
            if supervision::owner_of(&automation, &owners) == agent {
                because.push("owner");
            }
            let source = match &automation.trigger {
                Trigger::Calendar(calendar) => Some(calendar.source.as_str()),
                _ => None,
            };
            if references(&automation.action).iter().copied().chain(source).any(|reference| reference.starts_with(&script)) {
                because.push("script");
            }
            if automation.action.sources(space).iter().any(|code| launches(code, agent)) {
                because.push("launch");
            }
            if card.contains(&automation.id) {
                because.push("card");
            }
            (!because.is_empty()).then(|| Dependency {
                continuous: automation.trigger == Trigger::Continuous,
                active: automation.enabled,
                id: automation.id,
                name: automation.name,
                because,
            })
        })
        .collect())
}

/// Passe les automatisations `ids` au repreneur (scripts renommés selon `renames`), ou les met en pause sans lui.
/// `depending` se lit avant que la fiche parte : après, l’agent n’est plus connu et n’aurait plus d’automatisation à lui.
pub fn hand_over(state: &AppState, space: &Space, heir: Option<&str>, depending: &[Dependency], renames: &HashMap<String, String>) -> AppResult<Vec<Moved>> {
    let key = space_key(space);
    let mut moved = Vec::new();
    {
        let db = lock_db(state)?;
        for item in depending {
            let Some(mut automation) = load(&db, &key, &item.id)? else { continue };
            let before = row(&automation);
            match heir {
                Some(heir) => {
                    if item.because.contains(&"owner") {
                        automation.owner = Some(heir.to_string());
                    }
                    let rename = |reference: &mut String| {
                        if let Some(next) = renames.get(reference.as_str()) {
                            reference.clone_from(next);
                        }
                    };
                    match &mut automation.action {
                        Action::Steps { steps } => steps.iter_mut().for_each(|step| rename(&mut step.function)),
                        Action::Script { function, .. } => rename(function),
                        Action::Agent { .. } | Action::Unreadable => {}
                    }
                    if let Trigger::Calendar(calendar) = &mut automation.trigger {
                        rename(&mut calendar.source);
                    }
                }
                None => automation.enabled = false,
            }
            let after = row(&automation);
            if before != after {
                store(&db, &key, &automation)?;
            }
            moved.push(Moved { id: automation.id, name: automation.name, before, after });
        }
    }
    state.listening.changed();
    state.emit("automations:changed", Value::Null);
    Ok(moved)
}

/// Coupe le passage en cours de ces automatisations ; rend celles qui tournaient.
pub async fn stop_all(state: &Arc<AppState>, space: &Space, ids: &[String]) -> Vec<String> {
    let key = space_key(space);
    let mut stopped = Vec::new();
    for id in ids {
        // Une écoute en attente n’est pas un travail : la mise en pause la finit.
        let busy = passage(&key, id).is_some_and(|passage| passage.conversation.lock().is_ok_and(|conversation| conversation.is_some()));
        if busy && stop_passage(state, &key, id, None).await {
            stopped.push(id.clone());
        }
    }
    stopped
}

/// Rend les automatisations comme avant le retrait. Celle qui a changé depuis, ou supprimée, reste telle quelle : la
/// réponse la nomme.
pub fn take_back(state: &AppState, space: &Space, moved: &[Moved]) -> AppResult<Vec<String>> {
    let key = space_key(space);
    let mut kept = Vec::new();
    {
        let db = lock_db(state)?;
        for item in moved {
            let Some(mut automation) = load(&db, &key, &item.id)? else {
                kept.push(format!("« {} » a été supprimée depuis.", item.name));
                continue;
            };
            if row(&automation) != item.after {
                kept.push(format!("« {} » a changé depuis : laissée telle quelle.", item.name));
                continue;
            }
            automation.enabled = item.before["enabled"] == json!(true);
            automation.owner = item.before["owner"].as_str().map(str::to_string);
            automation.action = serde_json::from_value(item.before["action"].clone())?;
            automation.trigger = serde_json::from_value(item.before["trigger"].clone()).unwrap_or(automation.trigger);
            store(&db, &key, &automation)?;
        }
    }
    state.listening.changed();
    state.emit("automations:changed", Value::Null);
    Ok(kept)
}
