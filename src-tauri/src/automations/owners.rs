//! L’agent responsable d’une automatisation (A-27).

use super::api::Responsible;
use crate::kernel::state::AppState;
use std::collections::{HashMap, HashSet};
use super::definition::Automation;

/// Ce qui décide du responsable en vigueur : les fiches valides et les automatisations qu’elles prennent pour
/// déclencheurs (AP-6).
#[derive(Debug, Default)]
pub struct Owners {
    triggers: HashMap<String, String>,
    known: HashSet<String>,
}

impl Owners {
    fn from_roster(roster: &[crate::agents::api::Agent]) -> Self {
        let readable = roster.iter().filter(|agent| agent.error.is_none());
        Self::from_sheets(&readable.map(|agent| Responsible { id: agent.definition.id.clone(), built_in: agent.built_in, triggers: agent.definition.triggers.clone() }).collect::<Vec<_>>())
    }

    pub(super) fn from_sheets(agents: &[Responsible]) -> Self {
        let mut owners = Self::default();
        for agent in agents {
            owners.known.insert(agent.id.clone());
            if agent.built_in {
                continue;
            }
            for trigger in &agent.triggers {
                owners.triggers.entry(trigger.clone()).or_insert_with(|| agent.id.clone());
            }
        }
        owners
    }
}

/// Fiches de l’espace, lues sans tenir la base des automatisations (les fiches la prennent aussi).
pub fn trigger_owners(state: &AppState) -> Owners {
    state.port::<dyn crate::agents::api::Roster>().all(state).map(|roster| Owners::from_roster(&roster)).unwrap_or_default()
}

/// Responsable en vigueur : celui choisi, sinon (ancienne forme) l’agent que nommait son étape, sinon l’agent dont elle
/// lance un script gardé (AP-97), sinon la fiche qui la nomme, sinon Alfred. Un agent qui n’existe plus rend la main à
/// Alfred. L’agent qu’un script lance (A-36) se lit dans le compte rendu : il n’est connu qu’au passage.
pub fn owner_of(automation: &Automation, owners: &Owners) -> String {
    let launched = automation.action.legacy_agent();
    let chosen = automation
        .owner
        .as_deref()
        .or(launched)
        // A-38 : une automatisation d’agenda va à l’agent de sa source.
        .or_else(|| automation.trigger.source_agent())
        .map(str::to_string)
        .or_else(|| automation.action.script_agent().map(str::to_string))
        .or_else(|| owners.triggers.get(&automation.id).cloned());
    match chosen {
        Some(owner) if owners.known.contains(&owner) => owner,
        _ => crate::agents::api::ALFRED.to_string(),
    }
}

pub(super) fn owner_name(state: &AppState, owner: &str) -> String {
    state.port::<dyn crate::agents::api::Roster>().find(state, owner).ok().flatten().map(|agent| agent.definition.name).unwrap_or_else(|| owner.to_string())
}
