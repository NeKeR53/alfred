//! Modules attachés à un agent (AP-100, `docs/agents-et-pastille.md`) : ils disent avec quoi il travaille. Sa charte les nomme. Ils ne ferment rien : un agent peut utiliser un autre module si la demande le veut.

use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space::Space;

/// La liste d’une fiche, vérifiée : identifiant ou nom affiché d’un module de l’espace. Un module déjà sur la fiche y reste,
/// même désinstallé.
pub fn checked(space: &Space, wanted: &[String], before: &[String]) -> AppResult<Vec<String>> {
    let mut kept: Vec<String> = Vec::new();
    for asked in wanted.iter().map(|module| module.trim()).filter(|module| !module.is_empty()) {
        let id = if before.iter().any(|known| known == asked) || space.module(asked).is_ok() {
            asked.to_string()
        } else {
            let same = |id: &String| space.module(id).is_ok_and(|module| module.name.to_lowercase() == asked.to_lowercase());
            space.module_ids().into_iter().find(same).ok_or_else(|| AppError::new(format!("Le module « {asked} » n’existe pas dans cet espace.")))?
        };
        if !kept.contains(&id) {
            kept.push(id);
        }
    }
    Ok(kept)
}

#[cfg(test)]
mod tests;
