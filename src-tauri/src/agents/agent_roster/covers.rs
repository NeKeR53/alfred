//! Ce que les agents savent faire : leurs skills et leurs modules.

use crate::agents::api::Routable;
use std::collections::HashMap;

use super::card::all;
use crate::agents::api::Agent;
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

/// Un module s’appuie sur un skill, et un agent lance encore ce skill lui-même : à rebrancher sur le module, pour un seul
/// code et un seul historique (marche « page-skill », étape 6). Un `hint` joint à une réponse réussie, jamais un refus.
pub(crate) fn still_on_the_skill(state: &AppState, module: &str) -> Option<String> {
    let skill = state.port::<dyn crate::skills::api::ModuleSkills>().module_skill(&state.try_space()?, module)?;
    let agents: Vec<String> = all(state)
        .ok()?
        .into_iter()
        .filter(|agent| !agent.built_in && agent.definition.skills.contains(&skill) && !agent.definition.modules.iter().any(|known| known == module))
        .map(|agent| format!("{} (`{}`)", agent.definition.name, agent.definition.id))
        .collect();
    (!agents.is_empty()).then(|| {
        format!(
            "Reste à faire avant ton compte rendu : {} lance encore le skill « {skill} » sans passer par le module « {module} ». Rebranche l’agent (`alfred propose_agent` avec son `id`, `modules` avec ce module, `skills` sans ce skill), puis son automatisation (`alfred create_automation` avec son `id`) : `alfred guide page-skill`, étape 6. Si tu ne le fais pas, dis-le dans ton compte rendu.",
            agents.join(", ")
        )
    })
}

pub(super) fn excerpt(text: &str, limit: usize) -> String {
    crate::kernel::text::shorten(&text.split_whitespace().collect::<Vec<_>>().join(" "), limit)
}

/// Longueur gardée de la description d’un skill : assez pour dire ce qu’il couvre.
pub(super) const MAX_COVER: usize = 220;

/// Ce que les skills de chaque agent savent faire (AP-85) : Alfred choisit par capacité réelle, pas par nom. Une seule
/// lecture du disque pour tous. Un skill sans description n’a que son nom.
pub(super) fn covers(state: &AppState, agents: &[Agent]) -> HashMap<String, Vec<String>> {
    let names: Vec<String> = agents.iter().flat_map(|agent| agent.definition.skills.iter().cloned()).collect();
    let Some(space) = state.try_space().filter(|_| !names.is_empty()) else { return HashMap::new() };
    let known = state.port::<dyn crate::skills::api::SkillCatalog>().named(&space, &crate::kernel::layout::home_dir(), &names);
    let told = |skill: &String| match known.iter().find(|known| known.name == *skill).and_then(|known| known.description.as_deref()) {
        Some(description) => format!("{skill} ({})", excerpt(description, MAX_COVER)),
        None => skill.clone(),
    };
    agents.iter().map(|agent| (agent.definition.id.clone(), agent.definition.skills.iter().map(told).collect())).collect()
}

/// Les agents de métier valides, prêts à recevoir une demande (l’aiguilleur de la pastille, AP-91).
pub fn routable(state: &AppState) -> AppResult<Vec<Routable>> {
    let roster = all(state)?;
    let covers = covers(state, &roster);
    Ok(roster
        .iter()
        .filter(|agent| !agent.built_in && agent.error.is_none())
        .map(|agent| Routable {
            id: agent.definition.id.clone(),
            name: agent.definition.name.clone(),
            mission: agent.definition.mission.clone(),
            skills: covers.get(&agent.definition.id).cloned().unwrap_or_default(),
        })
        .collect())
}
