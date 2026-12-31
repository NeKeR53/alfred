//! Skills confiés à un agent (AP-82, `docs/agents-et-pastille.md`).
//!
//! Un skill coché sur la fiche d’un agent est son travail : les consignes d’Alfred et de ses workers le nomment avec son
//! agent, pour qu’Alfred le lui confie. Ce n’est plus un refus : le cœur ne refuse plus la commande d’un skill, ses
//! scripts ni les fonctions de son module (garde-fous d’Alfred retirés le 2026-12-22, `docs/garde-fous.md`). Seuls le
//! bac à sable et les permissions du harnais bornent une conversation.

use crate::agents::agent_roster::ALFRED;
use crate::kernel::state::AppState;

/// Les skills d’un agent, qu’Alfred lui laisse.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reserved {
    pub agent: String,
    pub name: String,
    pub skills: Vec<String>,
}

/// Cette conversation confie-t-elle au lieu de se servir des skills d’un agent ? Celle d’Alfred et celles de ses workers.
/// Ni un agent, ni ses délégués, ni une page, ni un passage d’automatisation, ni une réponse attendue en réunion, qui n’a
/// pas le temps d’un agent (AP-13).
pub fn applies(state: &AppState, conversation: &str) -> bool {
    let alfred = |conversation: &str| crate::agents::agent_roster::agent_of(state, conversation) == ALFRED;
    alfred(conversation)
        && crate::kernel::conversation_scope::scope_of(state, conversation).is_none()
        && !state.port::<dyn crate::kernel::contracts::user::Presence>().answering_in_meeting(conversation)
        && crate::agents::delegation::coordinator_of(state, conversation).is_none_or(|coordinator| {
            alfred(&coordinator) && crate::kernel::conversation_scope::scope_of(state, &coordinator).is_none()
        })
}

/// Skills cochés sur les fiches qui travaillent (lisibles). Relu à chaque demande : un agent créé dans cette
/// conversation compte tout de suite.
pub fn reserved(state: &AppState) -> Vec<Reserved> {
    let Ok(space) = state.space() else { return Vec::new() };
    let home = crate::kernel::layout::home_dir();
    crate::agents::agent_roster::all(state)
        .unwrap_or_default()
        .into_iter()
        .filter(|agent| !agent.built_in && agent.error.is_none() && !agent.definition.skills.is_empty())
        .filter_map(|agent| {
            let skills = state.port::<dyn crate::skills::api::SkillCatalog>().named(&space, &home, &agent.definition.skills);
            if skills.is_empty() {
                return None;
            }
            Some(Reserved {
                agent: agent.definition.id,
                name: agent.definition.name,
                skills: skills.into_iter().map(|skill| skill.name).collect(),
            })
        })
        .collect()
}
