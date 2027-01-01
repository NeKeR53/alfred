//! La couche de décision entre sa voix et les agents (AP-174) : la décision apprise `pastille/action`.
//!
//! Dans l’ordre : les règles écrites (`pill/orders.rs`), puis Laya, puis l’agent. Laya lit la phrase et la situation de
//! l’écran, et dit une action de [`ACTIONS`], ou `agent`. Le numéro et le nom de voix se lisent dans les mots, par le
//! code. Une action impossible sur cet écran ne compte jamais. Devant une question qui attend, seule `pastille/geste`
//! lit (accords).
//!
//! **Livrée apprise** (`actions_tete.bin`, repliée) : apprendre ses phrases de départ prend des minutes. La tête est faite
//! des seules phrases de `actions_depart/` et de `desk/` (`tests_actions.rs`). Une correction de l’utilisateur se retient
//! pour les mêmes mots ; « pas ça » vaut aussi pour une phrase très proche.

use std::sync::Arc;

pub(crate) use super::actions_choix::desk_phrases;
pub use super::actions_choix::{id_of, is_short, read_text, situation};
#[cfg(test)]
pub use super::actions_choix::*;
pub use super::actions_choix::{choose, confident, AGENT, ID, VIDEO_ID};
use super::actions_choix::names_computer;
use super::decide::decide_soon;
use super::decided::Waited;
use super::memory::{kept_read, store, trained};
use super::store::{self, Example, Source};
use crate::kernel::state::AppState;

/// L’action que Laya lit dans `text` (avec sa situation), si elle est sûre. N’attend jamais plus de [`super::WAIT`] :
/// modèle absent, froid, lent ou en panne, l’agent lit.
pub async fn read(state: &Arc<AppState>, text: &str) -> Option<&'static str> {
    if let Some(label) = crate::kernel::blocking::run(|| remembered(state, text)) {
        return confident(&label, 1.0);
    }
    let id = id_of(text);
    match decide_soon(state, id, text).await {
        Waited::Decided(decided) => {
            let situation = text.lines().nth(1).unwrap_or_default();
            let (choice, confidence) = choose(decided.probabilities.iter().map(|(label, p)| (label.as_str(), p.as_f64().unwrap_or_default())), situation);
            log::info!("Action à la voix : « {choice} » à {:.0} % en {} ms", confidence * 100.0, decided.ms);
            let action = confident(choice, confidence).filter(|id| decided.served && (*id != "lock" || names_computer(text)))?;
            (!crate::kernel::blocking::run(|| corrected_nearby(state, id, text))).then_some(action)
        }
        Waited::Failed(error) => {
            log::warn!("Action à la voix non lue : {}", error.message);
            None
        }
        Waited::Missing | Waited::Cold(_) | Waited::Slow(_) => None,
    }
}

/// Ressemblance au moins entre deux lectures pour qu’une correction vaille pour l’autre (mesurée, AP-177).
const NEAR_WORDS: f64 = 0.85;

/// Une correction « pas ça » vaut aussi pour une phrase très proche : leurs lectures, déjà faites, se ressemblent. Elle ne
/// va que vers l’agent : rapprocher ne fait jamais agir.
fn corrected_nearby(state: &AppState, id: &str, text: &str) -> bool {
    let near = || -> crate::kernel::error::AppResult<bool> {
        let Some(trained) = trained(state, id)? else { return Ok(false) };
        let Some(head) = trained.head.as_ref() else { return Ok(false) };
        let scaled = |text: &str| -> crate::kernel::error::AppResult<Option<Vec<f32>>> {
            Ok(kept_read(state, id, &store::read_key(&trained.asked, text))?.and_then(|kept| head.scaled(&kept.features).ok()))
        };
        let Some(said) = scaled(text)? else { return Ok(false) };
        for example in store(state, id)?.examples()? {
            if example.source == Source::Correction && example.label == AGENT && scaled(&example.text)?.is_some_and(|other| likeness(&said, &other) >= NEAR_WORDS) {
                return Ok(true);
            }
        }
        Ok(false)
    };
    near().unwrap_or_else(|error| {
        log::warn!("Action à la voix : corrections illisibles ({})", error.message);
        false
    })
}

/// Cosinus de deux lectures réduites.
fn likeness(a: &[f32], b: &[f32]) -> f64 {
    let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| f64::from(x * y)).sum::<f64>();
    dot(a, b) / (dot(a, a) * dot(b, b)).sqrt().max(1e-12)
}

/// Ce qu’une correction, ou un geste fait par l’agent, a dit de ces mêmes mots sur son poste, quel que soit l’écran.
fn remembered(state: &AppState, text: &str) -> Option<String> {
    // Les politesses ôtées : « avance donc, s’il te plaît » est la même demande.
    let words = |text: &str| crate::ai::api::bare(&store::normal(text.lines().next().unwrap_or_default()));
    let said = words(text);
    let examples: Vec<Example> = [ID, VIDEO_ID].iter().filter_map(|id| store(state, id).ok()?.examples().ok()).flatten().collect();
    let mine: Vec<_> = examples.into_iter().filter(|example| words(&example.text) == said).collect();
    // Le dernier l’emporte, une correction d’abord.
    mine.iter().rev().find(|example| example.source == Source::Correction).or(mine.last()).map(|example| example.label.clone())
}

#[cfg(test)]
#[path = "tests_actions.rs"]
mod tests;
