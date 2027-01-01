//! Les fiches : celles fournies d’office et celles de l’espace, leur lecture et leur écriture.

use super::old_limits;
use sha2::Digest;
use serde_json::{json, Value};
use sha2::Sha256;

use crate::agents::api::{Agent, Definition, ALFRED, BUILDER, CHANGED};
use crate::agents::api::scripts::{agent_dir, DIR};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;
use crate::kernel::space::{valid_id, Space};
use crate::kernel::Base;
use crate::agents::adapters::agent_cards as cards;
use crate::agents::adapters::agent_roster_store::approval;
use crate::agents::adapters::agent_roster_store as store;

impl Agent {
    pub(super) fn view(&self, creator: bool) -> Value {
        let available = self.error.is_none() && (self.definition.id != BUILDER || creator);
        json!({
            "id": self.definition.id,
            "name": self.definition.name,
            "mission": self.definition.mission,
            "icon": self.definition.icon(),
            "hue": self.definition.hue,
            "instructions": self.instructions,
            "skills": self.definition.skills,
            "provider": self.definition.provider,
            "model": self.definition.model,
            "effort": self.definition.effort,
            "modules": if self.built_in { Value::Null } else { json!(self.definition.modules) },
            "autonomy": self.definition.autonomy,
            "microphone": if self.built_in { Value::Null } else { json!(self.definition.microphone.unwrap_or(false)) },
            "removedTools": self.definition.removed_tools,
            "removedServers": self.definition.removed_servers,
            "triggers": self.definition.triggers,
            "builtIn": self.built_in,
            "createdBy": self.created_by,
            "available": available,
            "memorySource": memory_source(&self.definition.id),
            "error": self.error,
        })
    }
}

pub(super) fn built_in(id: &str) -> Option<Agent> {
    let (name, mission) = match id {
        ALFRED => ("Alfred", "L’agent principal : il confie chaque demande à l’agent de son métier, et propose d’en créer un quand il manque."),
        BUILDER => ("Builder", "Construit pages et modules : il connaît le SDK d’Alfred et pilote les outils de construction."),
        _ => return None,
    };
    Some(Agent {
        definition: Definition { id: id.into(), name: name.into(), mission: mission.into(), ..Definition::default() },
        instructions: String::new(),
        built_in: true,
        created_by: "alfred".into(),
        error: None,
    })
}

/// Le profil créateur est-il en vigueur ? Choisi, et sans refus des marketplaces (comme `isCreator` de la coquille).
pub fn is_creator(state: &AppState) -> bool {
    let chosen = state
        .app_db
        .lock()
        .ok()
        .and_then(|db| crate::kernel::app_db::get_setting(&db, crate::studio::api::PROFILE_SETTING).ok().flatten())
        .is_some_and(|value| value == "creator");
    chosen && state.port::<dyn crate::studio::api::Creation>().blocked_notice(state).is_none()
}

/// Source de la mémoire qui signe les notes de l’agent : `agent` pour Alfred (celle d’avant les agents), `agent:<id>`.
pub fn memory_source(agent: &str) -> String {
    if agent == ALFRED { crate::memory::api::AGENT_SOURCE.to_string() } else { format!("agent:{agent}") }
}

/// Empreinte de la fiche et de ses consignes : dit si une demande change quelque chose.
pub(super) fn fingerprint(definition: &Definition, instructions: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(serde_json::to_string(definition).unwrap_or_default());
    hasher.update(b"\n--\n");
    hasher.update(instructions.replace("\r\n", "\n").trim_end());
    crate::kernel::hex::encode(&hasher.finalize())
}

/// Lit la fiche `id` de l’espace, avec ses consignes (limites d’une ancienne fiche comprises) : `None` si elle n’existe pas ; une fiche illisible rend son erreur dans `Agent`.
pub(super) fn read_custom(space: &Space, id: &str) -> Option<(Definition, String, Option<String>)> {
    let (text, instructions) = cards::read(&agent_dir(space, id))?;
    match serde_json::from_str::<Definition>(&text) {
        Ok(mut definition) => {
            definition.id = id.to_string();
            let listens = definition.capabilities.as_ref().is_some_and(|list| list.iter().any(|id| id == "meetings"));
            definition.microphone.get_or_insert(listens);
            let instructions = match &definition.without_asking {
                Some(free) => old_limits::carried(free, &instructions),
                None => instructions,
            };
            Some((definition, instructions, None))
        }
        Err(error) => Some((
            Definition { id: id.into(), name: id.into(), ..Definition::default() },
            instructions,
            Some(format!("agent.json illisible : {error}")),
        )),
    }
}

pub(super) fn custom_ids(space: &Space) -> Vec<String> {
    let mut ids: Vec<String> = cards::folders(&space.root.join(DIR))
        .into_iter()
        .filter(|id| valid_id(id) && built_in(id).is_none())
        .take(200)
        .collect();
    ids.sort();
    ids
}

#[track_caller]
pub(super) fn lock_db(state: &AppState) -> AppResult<crate::kernel::held::Guard<'_, Base>> {
    let db = state.app_db()?;
    // Tables créées au premier usage, dans la base d’Alfred : hors de portée d’une écriture dans l’espace.
    store::create_tables(&db)?;
    Ok(db)
}

pub(super) fn custom(db: &Base, space: &Space, id: &str) -> Option<Agent> {
    let (definition, instructions, error) = read_custom(space, id)?;
    let created_by = approval(db, space, id).ok().flatten().map(|(_, by)| by).unwrap_or_else(|| "agent".into());
    Some(Agent { definition, instructions, built_in: false, created_by, error })
}

/// Toutes les fiches : Alfred, Builder, puis celles de l’espace par identifiant.
pub fn all(state: &AppState) -> AppResult<Vec<Agent>> {
    let mut agents: Vec<Agent> = [ALFRED, BUILDER].iter().filter_map(|id| built_in(id)).collect();
    let Some(space) = state.try_space() else { return Ok(agents) };
    let db = lock_db(state)?;
    agents.extend(custom_ids(&space).iter().filter_map(|id| custom(&db, &space, id)));
    Ok(agents)
}

pub fn find(state: &AppState, id: &str) -> AppResult<Option<Agent>> {
    if let Some(agent) = built_in(id) {
        return Ok(Some(agent));
    }
    if !valid_id(id) {
        return Ok(None);
    }
    let space = state.space()?;
    let db = lock_db(state)?;
    Ok(custom(&db, &space, id))
}

/// L’agent `id`, s’il peut travailler : Builder demande le profil créateur, une fiche de l’espace d’être lisible.
pub fn usable(state: &AppState, id: &str) -> AppResult<Agent> {
    let Some(agent) = find(state, id)? else {
        return Err(AppError::new(format!("L’agent « {id} » n’existe pas : `alfred agents` les liste.")));
    };
    if let Some(error) = &agent.error {
        return Err(AppError::new(format!("La fiche de l’agent « {id} » est illisible : {error}")));
    }
    if id == BUILDER && !is_creator(state) {
        return Err(AppError::new("Builder n’est disponible qu’avec le profil créateur."));
    }
    Ok(agent)
}

pub(super) fn trimmed(text: &str) -> String {
    text.replace("\r\n", "\n").trim().to_string()
}

pub(super) fn write_files(space: &Space, definition: &Definition, instructions: &str) -> AppResult<()> {
    let card = format!("{}\n", serde_json::to_string_pretty(definition)?);
    let instructions = if instructions.is_empty() { String::new() } else { format!("{instructions}\n") };
    cards::write(&agent_dir(space, &definition.id), &card, &instructions)
}

/// Pourquoi l’agent `id` ne peut pas tenir la conversation d’une étape agent (A-21). Lit la fiche, sans la base.
/// Alfred : toujours ; Builder : jamais (il construit, une automatisation tourne sans personne) ; une
/// fiche : lisible.
pub fn automation_problem(space: &Space, id: &str) -> Option<String> {
    if id == ALFRED {
        return None;
    }
    if id == BUILDER {
        return Some(crate::kernel::i18n::fr("Builder construit pages et modules : une automatisation lance Alfred ou un agent à fiche.").into());
    }
    let Some((_, _, error)) = valid_id(id).then(|| read_custom(space, id)).flatten() else {
        return Some(crate::kernel::i18n::fr(format!("L’agent « {id} » n’existe pas : les agents se créent dans Réglages › Agents.")));
    };
    error.map(|error| crate::kernel::i18n::fr(format!("La fiche de l’agent « {id} » est illisible : {error}")))
}

/// Sources de la mémoire réglables, une par agent hors Alfred (qui garde la source `agent`) : Builder pour un profil
/// créateur, puis chaque fiche validée.
pub fn memory_sources(state: &AppState) -> Vec<(String, String)> {
    let creator = is_creator(state);
    all(state)
        .unwrap_or_default()
        .into_iter()
        .filter(|agent| agent.definition.id != ALFRED && agent.error.is_none())
        .filter(|agent| agent.definition.id != BUILDER || creator)
        .map(|agent| (memory_source(&agent.definition.id), agent.definition.name))
        .collect()
}

/// Dit que la fiche a changé. `harness` : ce que le harnais reçoit au lancement n’est plus le même ; la session ouverte
/// reprend au message suivant (`agent/store.ts`). Le mode, la coquille le lit déjà dans la fiche.
pub(super) fn emit_changed(state: &AppState, before: Option<&Definition>, after: &Definition) {
    let given = |definition: &Definition| {
        (definition.skills.clone(), definition.modules.clone(), definition.removed_tools.clone(), definition.removed_servers.clone())
    };
    let harness = before.is_some_and(|before| given(before) != given(after));
    state.emit(CHANGED, json!({ "agent": after.id, "harness": harness }));
}
