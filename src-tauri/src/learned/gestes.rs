//! Les gestes de la voix (AP-110) : la décision apprise `pastille/geste`. Quand une question, un choix, un brouillon ou
//! des contenus sont à l’écran, elle lit ce que l’utilisateur veut en faire : « nickel, balance » accorde, « celle
//! d’avant » revient en arrière.
//!
//! - **Choix** : neuf gestes, toujours les mêmes. Les boutons changent à chaque question, la décision n’a donc rien à
//!   réapprendre : le rang et le libellé se lisent dans les mots (`pill/gestures.rs`).
//! - **Avant elle** : les phrases exactes (`pill/questions.rs`, `pill/consent.rs`), immédiates et sans modèle.
//! - **Sûre** : sa tête est apprise et calibrée, et sa confiance passe le seuil du geste ([`sure`]). Sinon les mots vont à
//!   l’agent, comme avant ; ce qu’il comprend devient un exemple.
//! - **Un accord** agit vers l’extérieur : il lui faut aussi l’avis du code (`consent::may_agree`). Une négation, une
//!   réserve, une question, un moment ou un nom ne l’accordent jamais, quoi que dise le modèle.
//! - **Exemples de départ** en cinq langues (`gestes_depart.json`), jamais ceux du jeu d’essai (`essai_gestes.json`).

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use super::store::{Example, Source};
use super::{model, Decided, Definition, Owner};
use crate::error::AppError;
use crate::state::AppState;

pub const ID: &str = "pastille/geste";

/// Attente maximale d’une lecture. Au-delà, les mots partent à l’agent, qui met plusieurs secondes : un ordinateur
/// sans carte graphique a le temps de lire.
pub const WAIT: Duration = Duration::from_millis(900);

/// Au-delà, ce n’est plus un geste : une demande pour l’agent.
pub const MAX_WORDS: usize = 160;

const INSTRUCTIONS: &str = "Que veut l’utilisateur pour ce qui est affiché à l’écran ?";

/// Ce que l’utilisateur veut faire de ce qui est affiché.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Gesture {
    Agree,
    Refuse,
    Change,
    Next,
    Previous,
    See,
    Close,
    Choose,
    /// Attendre, une question, une autre demande : l’agent.
    Other,
}

/// (geste, identifiant, nom montré, texte lu par le modèle).
const GESTURES: [(Gesture, &str, &str, &str); 9] = [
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
        title: crate::i18n::fr("Que veut l’utilisateur pour ce qui est affiché dans la pastille ?").to_string(),
        instructions: INSTRUCTIONS.to_string(),
        choices: GESTURES.iter().map(|(_, id, name, text)| (id.to_string(), name.to_string(), text.to_string())).collect(),
    }
}

/// Phrases de départ, par geste puis par langue.
fn written() -> &'static BTreeMap<String, BTreeMap<String, Vec<String>>> {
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

/// Les mots déjà entendus dans un accord : ceux des exemples de départ, puis ceux que l’agent a rangés.
pub fn agreements(state: &AppState) -> HashSet<String> {
    let learned = super::store(state, ID).and_then(|store| store.examples()).unwrap_or_default();
    let known = starts().into_iter().chain(learned);
    let texts: Vec<String> = known.filter(|example| example.label == Gesture::Agree.id()).map(|example| example.text).collect();
    crate::pill::consent::vocabulary(texts.iter().map(String::as_str))
}

/// Une panne de lecture se dit une fois dans le journal ; les mots vont à l’agent.
fn failed(error: &AppError) {
    static TOLD: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let mut told = TOLD.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if !told.contains(&error.message) {
        log::warn!("Gestes de la voix indisponibles, l’agent lit les mots : {}", error.message);
        told.push(error.message.clone());
    }
}

/// Une question ou un contenu paraît : le modèle se charge et les exemples de départ s’apprennent avant la première phrase.
pub fn prepare(state: &Arc<AppState>) {
    model::preload(state);
    if cfg!(test) || model::installed(state).is_none() {
        return;
    }
    let state = state.clone();
    crate::blocking::spawn(async move {
        let _ = tokio::task::spawn_blocking(move || super::refresh(&state, ID)).await;
    });
}

/// Le geste que disent ces mots, s’il est sûr ; [`Gesture::Other`] : autre chose, sans aucun doute. N’attend jamais plus de [`WAIT`]. Modèle absent, froid, lent ou en panne :
/// `None`, et l’agent les lit.
pub async fn read(state: &Arc<AppState>, text: &str) -> Option<Gesture> {
    if text.chars().count() > MAX_WORDS || text.contains('\n') {
        return None;
    }
    if !cfg!(test) {
        model::installed(state)?;
        if !model::warm() {
            prepare(state);
            return None;
        }
    }
    let (worker, owned) = (state.clone(), text.to_string());
    let reading = tokio::task::spawn_blocking(move || super::decide(&worker, ID, &owned));
    let decided = match tokio::time::timeout(WAIT, reading).await {
        Ok(Ok(Ok(decided))) => decided,
        Ok(Ok(Err(error))) => {
            failed(&error);
            return None;
        }
        Ok(Err(_)) => return None,
        Err(_) => {
            log::info!("Gestes de la voix : plus de {} ms, l’agent lit les mots", WAIT.as_millis());
            return None;
        }
    };
    let gesture = sure(&decided);
    log::info!(
        "Gestes de la voix : « {} » à {:.0} % en {} ms, {}",
        decided.choice,
        decided.confidence * 100.0,
        decided.ms,
        if gesture.is_some() { "sûr" } else { "pas sûr" }
    );
    gesture
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::super::model::{tests::set_fake, Read};
    use super::super::vega::{EngineAnswer, Question};
    use super::*;
    use crate::clients::testing::test_state;

    /// Un lecteur qui reconnaît le geste des phrases de départ, et « envoie » pour les autres. Un peu de bruit propre au texte.
    fn fake(text: &str, question: &Question) -> Read {
        let known = starts().into_iter().find(|example| example.text == text).map(|example| example.label);
        let gesture = known.unwrap_or_else(|| if text.contains("envoie") { "accord".into() } else { "autre".to_string() });
        let topic = question.labels.iter().position(|label| *label == gesture).unwrap_or(0);
        let mut seed = text.bytes().fold(1469598103934665603u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(1099511628211));
        let features = (0..900)
            .map(|index| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let noise = ((seed >> 33) as f32 / (1u64 << 31) as f32 - 0.5) * 0.2;
                noise + if index / 100 == topic { 1.0 } else { 0.0 }
            })
            .collect();
        let n = question.labels.len();
        let engine = EngineAnswer { probs: vec![1.0 / n as f64; n], confidence: 0.1, set: None, abstain: true, unbound: false, steps: 1, energy: 0.0 };
        Read { features, engine, tokens: 1, ms: 1 }
    }

    #[test]
    fn the_start_phrases_cover_each_gesture_and_never_the_test_set() {
        let starts = starts();
        for (gesture, id, ..) in GESTURES {
            assert_eq!(Gesture::from_id(id), Some(gesture));
            assert!(starts.iter().filter(|example| example.label == id).count() >= 40, "{id}");
        }
        assert!(starts.iter().all(|example| Gesture::from_id(&example.label).is_some()));
        let test: serde_json::Value = serde_json::from_str(include_str!("essai_gestes.json")).unwrap();
        let texts = |value: &serde_json::Value| value.as_array().map(|list| list.iter().filter_map(|text| text.as_str().map(super::super::store::normal)).collect::<Vec<_>>());
        let tried: HashSet<String> = test.as_object().unwrap().values().chain(test["verification"].as_object().unwrap().values()).filter_map(texts).flatten().collect();
        assert!(tried.len() > 350);
        let copied: Vec<&str> = starts.iter().map(|example| example.text.as_str()).filter(|text| tried.contains(&super::super::store::normal(text))).collect();
        assert!(copied.is_empty(), "{copied:?}");
    }

    /// Quoi que dise le modèle, aucun piège du jeu n’accorde : le code seul les retient tous.
    #[test]
    fn no_trap_of_the_test_set_ever_agrees() {
        let test: serde_json::Value = serde_json::from_str(include_str!("essai_gestes.json")).unwrap();
        let known = crate::pill::consent::vocabulary(written()["accord"].values().flatten().map(String::as_str));
        for traps in [&test["pieges"], &test["verification"]["pieges"]] {
            for text in traps.as_array().unwrap().iter().filter_map(|text| text.as_str()) {
                assert!(!crate::pill::consent::agrees(text) && !crate::pill::consent::may_agree(text, &known, "Envoyer"), "{text}");
            }
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_sure_gesture_is_read_and_the_rest_goes_to_the_agent() {
        let (state, _dir) = test_state();
        // Sans modèle : l’agent.
        assert_eq!(read(&state, "Bon allez envoie").await, None);
        set_fake(&state, Arc::new(|text, question| Ok(fake(text, question))));
        // Rien d’appris : l’agent.
        assert_eq!(read(&state, "Bon allez envoie").await, None);
        crate::blocking::run(|| super::super::fit(&state, ID)).unwrap();
        assert_eq!(read(&state, "Bon allez envoie").await, Some(Gesture::Agree));
        assert_eq!(read(&state, "Il fait beau").await, Some(Gesture::Other));
        assert_eq!(read(&state, &"envoie ".repeat(40)).await, None);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_model_that_never_answers_does_not_hold_the_words() {
        let (state, _dir) = test_state();
        set_fake(
            &state,
            Arc::new(|text, question| {
                std::thread::sleep(Duration::from_secs(4));
                Ok(fake(text, question))
            }),
        );
        let started = Instant::now();
        assert_eq!(read(&state, "Bon allez envoie").await, None);
        assert!(started.elapsed() < WAIT + Duration::from_secs(1), "{:?}", started.elapsed());
    }
}
