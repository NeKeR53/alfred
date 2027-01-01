//! L’aiguilleur de la pastille (AP-91) : ses choix (les agents, Alfred, la suite) tels que le modèle les lit.

use super::definition::{Definition, Owner};
use crate::ai::api::Workforce;
/// `ALFRED` : le choix « Alfred s’en occupe ».
pub use crate::ai::api::{ALFRED, ROUTING_ID as ID};
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

/// Le choix « la suite de l’échange en cours » (AP-127) : à l’agent qui vient de parler, sinon à Alfred. Le modèle lit ce
/// nom ; aucun agent ne peut le porter (« : »).
pub const FOLLOWS: &str = "alfred:suite";

const INSTRUCTIONS: &str = "Quel agent doit traiter cette demande ? Réponds alfred si aucun agent ne la couvre, si elle concerne plusieurs agents ou si elle est floue.";

const ALFRED_TEXT: &str = "Alfred : une petite question, une demande floue, une demande pour plusieurs agents, ou créer un agent.";

pub const FOLLOWS_TEXT: &str = "Suite de l’échange : une phrase courte qui ne se comprend qu’avec ce qui vient d’être dit ou montré.";

/// Le texte d’un agent lu par le modèle.
pub fn option_text(name: &str, mission: &str, skills: &[String]) -> String {
    let mission = mission.trim().trim_end_matches('.');
    if skills.is_empty() {
        format!("{name} : {mission}.")
    } else {
        format!("{name} : {mission}. Skills : {}.", skills.join(" ; "))
    }
}

pub fn definition(state: &AppState) -> AppResult<Definition> {
    let mut choices: Vec<(String, String, String)> = state.port::<dyn Workforce>().routable(state)?
        .into_iter()
        .map(|agent| {
            let text = option_text(&agent.name, &agent.mission, &agent.skills);
            (agent.id, agent.name, text)
        })
        .collect();
    choices.push((FOLLOWS.to_string(), crate::kernel::i18n::tr("Suite de l’échange"), FOLLOWS_TEXT.to_string()));
    choices.push((ALFRED.to_string(), "Alfred".to_string(), ALFRED_TEXT.to_string()));
    Ok(Definition {
        id: ID.to_string(),
        owner: Owner::Alfred,
        title: crate::kernel::i18n::fr("À quel agent va une demande dite dans la pastille ? (alfred : Alfred s’en occupe)").to_string(),
        instructions: INSTRUCTIONS.to_string(),
        choices,
        rest: ALFRED,
    })
}
