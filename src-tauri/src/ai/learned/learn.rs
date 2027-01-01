//! Apprendre : noter les mots de l’utilisateur, et ce que la suite dit de la prédiction.

use super::decided::MAX_TEXT;
use super::fit::schedule_fit;
use super::measures::measure;
use super::memory::{memory_key, predictions, store};
use super::registry::definition;
use super::store::{self, Example, Source};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

/// Note un exemple : `text`, des mots de l’utilisateur, vaut `label`. Les appelants n’en passent pas d’autres (demande
/// de la pastille, correction pendant une demande de l’utilisateur). Mesure l’accord avec la dernière prédiction, puis relance l’apprentissage en
/// arrière-plan. Rend la source retenue : un choix d’Alfred qui contredit la prédiction est une correction.
pub fn learn(state: &AppState, id: &str, text: &str, label: &str, source: Source) -> AppResult<Source> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > MAX_TEXT {
        return Err(AppError::new(format!("Décision apprise : le texte est vide ou dépasse {MAX_TEXT} caractères.")));
    }
    let definition = definition(state, id)?;
    if !definition.labels().iter().any(|known| known == label) {
        let known = definition.labels().join(", ");
        return Err(AppError::new(format!("Décision apprise « {id} » : « {label} » n’est pas un choix ({known}).")));
    }
    let store = store(state, id)?;
    let predicted = predictions().remove(&(memory_key(state, id)?, store::normal(text)));
    // Alfred choisit quand l’aiguilleur doute : un choix d’Alfred qui contredit sa prédiction le corrige, avec le
    // même poids qu’une correction. L’utilisateur n’a rien à corriger lui-même.
    let source = match &predicted {
        Some(predicted) if source == Source::Alfred && predicted.choice != label => Source::Correction,
        _ => source,
    };
    store.add(&Example { text: text.to_string(), label: label.to_string(), source, weight: source.weight(), at: crate::kernel::clock::now_millis() })?;
    if let Some(predicted) = &predicted {
        let agreed = predicted.choice == label;
        let measures = measure(state, id, |measures| {
            measures.compared += 1;
            measures.agreed += u64::from(agreed);
            if predicted.shadow {
                measures.shadow_compared += 1;
                measures.shadow_agreed += u64::from(agreed);
            }
            // Une seule fois par demande, et seulement si elle était partie seule.
            if predicted.routed && !agreed {
                measures.corrected += 1;
            }
        })?;
        log::info!(
            "Décision apprise {id} : prédit « {} », retenu « {label} » ({}) ; accord {}/{}{}",
            predicted.choice,
            if source == Source::Correction { "correction" } else { "accord" },
            measures.agreed,
            measures.compared,
            if predicted.shadow { " (mode ombre)" } else { "" }
        );
    }
    schedule_fit(state, id);
    Ok(source)
}

/// La demande est partie vers `choice` et non vers le choix lu (le poids du sujet en main, AP-141) : c’est lui que la
/// suite confirme ou corrige.
pub fn proposed(state: &AppState, id: &str, text: &str, choice: &str) {
    if let Ok(key) = memory_key(state, id) {
        if let Some(predicted) = predictions().get_mut(&(key, store::normal(text))) {
            predicted.choice = choice.to_string();
        }
    }
}

/// Une demande routée seule : comptée, pour mesurer les corrections qui suivent.
pub fn routed(state: &AppState, id: &str, text: &str) {
    if let Ok(key) = memory_key(state, id) {
        if let Some(predicted) = predictions().get_mut(&(key, store::normal(text))) {
            predicted.routed = true;
        }
    }
    let _ = measure(state, id, |measures| measures.routed += 1);
}
