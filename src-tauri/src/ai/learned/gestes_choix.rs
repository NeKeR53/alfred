//! Les gestes de la voix (AP-110) : leurs neuf choix, leurs seuils et leurs phrases de départ.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use super::decided::Decided;
use super::definition::{Definition, Owner};
use super::store::{Example, Source};
/// `MAX_WORDS` : au-delà, ce n’est plus un geste, mais une demande pour l’agent.
pub use crate::ai::api::{Gesture, GESTURE_ID as ID, GESTURE_MAX_WORDS as MAX_WORDS};

const INSTRUCTIONS: &str = "Que veut l’utilisateur pour ce qui est affiché à l’écran ?";

/// (geste, identifiant, nom montré, texte lu par le modèle).
pub(super) const GESTURES: [(Gesture, &str, &str, &str); 9] = [
    (Gesture::Agree, "accord", "Accorder", "faire l’action proposée, telle quelle, maintenant"),
    (Gesture::Refuse, "refus", "Refuser", "ne pas la faire, abandonner"),
    (Gesture::Change, "modifier", "Modifier", "changer quelque chose avant"),
    (Gesture::Next, "suivant", "Suivant", "voir le contenu suivant"),
    (Gesture::Previous, "precedent", "Précédent", "revoir le contenu précédent"),
    (Gesture::See, "voir", "Montrer", "ouvrir un élément précis pour le lire"),
    (Gesture::Close, "fermer", "Fermer", "fermer ce qui est montré"),
    (Gesture::Choose, "choisir", "Choisir", "choisir une des réponses proposées"),
    (Gesture::Other, "autre", "Autre chose", "attendre, une question ou une autre demande"),
];

impl Gesture {
    pub fn id(self) -> &'static str {
        GESTURES.iter().find(|(gesture, ..)| *gesture == self).map_or("autre", |(_, id, ..)| id)
    }

    pub fn from_id(id: &str) -> Option<Self> {
        GESTURES.iter().find(|(_, known, ..)| *known == id).map(|(gesture, ..)| *gesture)
    }
}

/// Les gestes, tels qu’un agent les nomme.
pub fn ids() -> Vec<&'static str> {
    GESTURES.iter().map(|(_, id, ..)| *id).collect()
}

pub fn definition() -> Definition {
    Definition {
        id: ID.to_string(),
        owner: Owner::Alfred,
        title: crate::kernel::i18n::fr("Que veut l’utilisateur pour ce qui est affiché dans la pastille ?").to_string(),
        instructions: INSTRUCTIONS.to_string(),
        choices: GESTURES.iter().map(|(_, id, name, text)| (id.to_string(), name.to_string(), text.to_string())).collect(),
        rest: "autre",
    }
}

/// Phrases de départ, par geste puis par langue.
pub(super) fn written() -> &'static BTreeMap<String, BTreeMap<String, Vec<String>>> {
    static WRITTEN: OnceLock<BTreeMap<String, BTreeMap<String, Vec<String>>>> = OnceLock::new();
    WRITTEN.get_or_init(|| serde_json::from_str(include_str!("gestes_depart.json")).unwrap_or_default())
}

/// Un geste est sûr si sa probabilité calibrée passe ce seuil. Celui d’un accord vient des mesures
/// (`docs/analyse-decision-rapide.md`) : aucun envoi à tort sur le jeu d’essai.
fn threshold(gesture: Gesture) -> f64 {
    match gesture {
        Gesture::Agree => 0.7,
        _ => 0.6,
    }
}

/// Le geste d’une réponse calibrée, si sa confiance suffit.
pub fn confident(id: &str, confidence: f64) -> Option<Gesture> {
    Gesture::from_id(id).filter(|gesture| confidence >= threshold(*gesture))
}

/// Le geste d’une décision, si elle est sûre.
pub fn sure(decided: &Decided) -> Option<Gesture> {
    confident(&decided.choice, decided.confidence).filter(|_| decided.served)
}

/// Phrases de départ de la décision.
pub fn starts() -> Vec<Example> {
    written()
        .iter()
        .flat_map(|(gesture, languages)| languages.values().flatten().map(move |text| (gesture, text)))
        .map(|(gesture, text)| Example { text: text.clone(), label: gesture.clone(), source: Source::Depart, weight: Source::Depart.weight(), at: 0 })
        .collect()
}
