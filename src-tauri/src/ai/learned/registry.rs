//! Les décisions que ce poste sait apprendre : leur définition et leurs exemples de départ.

use super::definition::Definition;
use super::memory::store;
use super::store::Example;
use super::{actions_choix, adresse_choix, depart, gestes_choix, pastille_choix};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

/// Toutes les décisions apprises de l’espace.
pub fn definitions(state: &AppState) -> AppResult<Vec<Definition>> {
    Ok(vec![pastille_choix::definition(state)?, gestes_choix::definition(), adresse_choix::definition(), actions_choix::definition()])
}

pub fn definition(state: &AppState, id: &str) -> AppResult<Definition> {
    if id == pastille_choix::ID {
        return pastille_choix::definition(state);
    }
    if id == gestes_choix::ID {
        return Ok(gestes_choix::definition());
    }
    if id == adresse_choix::ID {
        return Ok(adresse_choix::definition());
    }
    if id == actions_choix::ID {
        return Ok(actions_choix::definition());
    }
    if id == actions_choix::VIDEO_ID {
        return Ok(actions_choix::video_definition());
    }
    Err(AppError::new(format!("Aucune décision apprise « {id} » : `alfred learned_decisions` les liste.")))
}

/// Les exemples de départ d’une décision : ceux de l’aiguilleur (`depart.rs`), ceux des gestes de la voix (`gestes_choix.rs`) et de la conversation (`adresse_choix.rs`).
pub(super) fn starts(state: &AppState, id: &str) -> AppResult<Vec<Example>> {
    if id == gestes_choix::ID {
        return Ok(gestes_choix::starts());
    }
    if id == adresse_choix::ID {
        return Ok(adresse_choix::starts());
    }
    if id == actions_choix::ID {
        return Ok(actions_choix::starts());
    }
    if id == actions_choix::VIDEO_ID {
        return Ok(actions_choix::video_starts());
    }
    if id != pastille_choix::ID {
        return Ok(Vec::new());
    }
    let agents = state.port::<dyn crate::ai::api::Workforce>().routable(state)?;
    let store = store(state, id)?;
    depart::prune(&store, &agents)?;
    Ok(depart::examples(&store, &agents))
}

/// Empreinte des exemples de départ : changés (agent ajouté, fiche changée, exemples écrits par Alfred), la tête
/// réapprend.
pub(crate) fn start_key(starts: &[Example]) -> String {
    use sha2::Digest;
    let mut hasher = sha2::Sha256::new();
    // La façon d’apprendre (`teach.rs`) : elle change, tout se réapprend une fois.
    hasher.update([2]);
    for example in starts {
        hasher.update(example.label.as_bytes());
        hasher.update([0]);
        hasher.update(example.text.as_bytes());
        hasher.update([1]);
    }
    hasher.finalize().iter().take(12).map(|byte| format!("{byte:02x}")).collect()
}
