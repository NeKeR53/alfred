use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::super::model::{tests::set_fake, Read};
use super::super::vega::{EngineAnswer, Question};
use super::*;
use crate::accounts::clients::testing::test_state;

fn words(text: &str) -> HashSet<String> {
    super::super::store::normal(text).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

fn phrases(json: &str) -> Vec<(String, String)> {
    let written: BTreeMap<String, BTreeMap<String, Vec<String>>> = serde_json::from_str(json).unwrap();
    written.into_iter().flat_map(|(choice, languages)| languages.into_values().flatten().map(move |text| (choice.clone(), text))).collect()
}

#[test]
fn the_start_phrases_cover_each_choice_and_language() {
    let written = written();
    for (choice, id, ..) in CHOICES {
        assert_eq!(Choice::from_id(id), Some(choice));
        for (language, least) in [("fr", 45), ("en", 15), ("de", 15), ("es", 15), ("it", 15)] {
            assert!(written[id][language].len() >= least, "{id} {language}");
        }
    }
    assert_eq!(starts().len(), written.values().flat_map(|l| l.values()).map(Vec::len).sum::<usize>());
    assert!(starts().iter().all(|example| example.text.starts_with("Vous : ") || example.text.starts_with("Autre : ") || example.text.starts_with("Alfred : ")));
}

/// Le jeu d’essai ne reprend aucune phrase de départ, ni une phrase presque pareille (mêmes mots à 70 %).
#[test]
fn the_test_set_is_never_in_the_start_phrases() {
    let start: Vec<HashSet<String>> = phrases(include_str!("../adresse_depart.json")).iter().map(|(_, text)| words(text)).collect();
    let tried = phrases(include_str!("../essai_adresse.json"));
    assert_eq!(tried.len(), 90);
    let close: Vec<&str> = tried
        .iter()
        .filter(|(_, text)| {
            let said = words(text);
            start.iter().any(|known| {
                let shared = known.intersection(&said).count() as f64;
                shared / known.union(&said).count() as f64 > 0.7
            })
        })
        .map(|(_, text)| text.as_str())
        .collect();
    assert!(close.is_empty(), "{close:?}");
}

#[test]
fn a_name_called_is_told_from_a_name_quoted() {
    for text in [
        "Alfred, trouve-nous un train pour Lyon",
        "Dis Alfred, ajoute du lait",
        "Bon, Alfred, supprime le rendez-vous",
        "Et aussi, Alfred, ajoute les œufs",
        "Al Fred, cherche la météo",
        "Alfrède, envoie-moi le devis",
        "Okay Alfred, cancel the meeting",
    ] {
        assert_eq!(calls_alfred(text), Call::Head, "{text}");
    }
    for text in [
        "Alfred trouve-nous un hôtel",
        "Trouve-nous un train, Alfred",
        "Tu peux me noter ça, Alfred, s’il te plaît",
        "Montre-moi les photos de samedi Alfred",
    ] {
        assert_eq!(calls_alfred(text), Call::Elsewhere, "{text}");
    }
    for text in [
        "Dis-moi, est-ce que tu as reçu, Alfred, mon message ?",
        "Est-ce que tu peux Alfred me lire le courrier ?",
        "Alors tu n’as rien à me dire ce soir, Alfred ?",
    ] {
        assert_eq!(calls_alfred(text), Call::Asked, "{text}");
    }
    for text in [
        "Alfred a trouvé le train hier",
        "Je demanderai à Alfred",
        "Alfred, c’est mon grand-père",
        "Alfred est très poli",
        "C’est Alfred qui l’a dit",
        "Alfred found the train yesterday",
        "I will ask Alfred",
        "Quel temps fait-il ?",
    ] {
        assert_ne!(calls_alfred(text), Call::Head, "{text}");
    }
    for text in ["Alfred a trouvé le train hier", "Je demanderai à Alfred", "Quel temps fait-il ?", "I will ask Alfred", "Ich frage später Alfred"] {
        assert_eq!(calls_alfred(text), Call::No, "{text}");
    }
}

/// Sans modèle sûr, aucun piège des deux jeux ne part seul, sauf une question qui tutoie Alfred.
#[test]
fn without_a_sure_model_nothing_that_is_not_a_request_leaves_alone() {
    for json in [include_str!("../adresse_depart.json"), include_str!("../essai_adresse.json")] {
        for (choice, text) in phrases(json) {
            if choice != "demande" && !text.starts_with("Autre") {
                let said = text.rsplit('\n').next().unwrap().trim_start_matches("Vous : ");
                if calls_alfred(said) == Call::Asked {
                    eprintln!("piège qui part : {said}");
                    continue;
                }
                assert_ne!(act(None, calls_alfred(said), Speaker::User, false), Action::Direct, "{said}");
            }
        }
    }
}

#[test]
fn only_the_user_calling_alfred_sends_a_request_alone() {
    use Action::*;
    let request = Some(Choice::Request);
    for (choice, called, speaker, following, expected) in [
        (request, Call::Head, Speaker::User, false, Direct),
        (request, Call::Elsewhere, Speaker::User, false, Direct),
        (request, Call::No, Speaker::User, true, Direct),
        (request, Call::No, Speaker::User, false, Propose),
        (request, Call::Head, Speaker::Other, false, Propose),
        (request, Call::Head, Speaker::Unknown, true, Propose),
        (Some(Choice::Help), Call::No, Speaker::Other, false, Help),
        // Appelé par son nom, il répond toujours à l’utilisateur.
        (Some(Choice::Rest), Call::Head, Speaker::User, true, Direct),
        (Some(Choice::Rest), Call::Asked, Speaker::User, false, Direct),
        (Some(Choice::Rest), Call::Elsewhere, Speaker::User, false, Nothing),
        (Some(Choice::Help), Call::Elsewhere, Speaker::User, false, Direct),
        (request, Call::Asked, Speaker::Other, false, Propose),
        (None, Call::Head, Speaker::User, false, Direct),
        (None, Call::Elsewhere, Speaker::User, false, Propose),
        (None, Call::Head, Speaker::Other, false, Nothing),
        (None, Call::No, Speaker::User, true, Nothing),
    ] {
        assert_eq!(act(choice, called, speaker, following), expected, "{choice:?} {called:?} {speaker:?} {following}");
    }
}

#[test]
fn the_text_read_keeps_the_phrase_whole_then_the_two_before_it() {
    let before = [("Vous", "Un"), ("Autre", "Deux"), ("Alfred", "Trois")];
    assert_eq!(read_text(&before, "Vous", "Quatre"), "Autre : Deux\nAlfred : Trois\nVous : Quatre");
    let long = "mot ".repeat(95);
    let text = read_text(&[("Vous", &long), ("Autre", "court")], "Vous", &long);
    assert!(text.starts_with("Autre : court\nVous : ") && text.chars().count() <= MAX_READ, "{text}");
}

/// Un lecteur qui reconnaît les phrases de départ ; pour les autres, « rien ».
fn fake(text: &str, question: &Question) -> Read {
    let known = starts().into_iter().find(|example| example.text == text).map(|example| example.label);
    let choice = known.unwrap_or_else(|| "rien".to_string());
    let topic = question.labels.iter().position(|label| *label == choice).unwrap_or(0);
    let mut seed = text.bytes().fold(1469598103934665603u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(1099511628211));
    let features = (0..300)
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

#[tokio::test(flavor = "multi_thread")]
async fn a_sure_choice_is_read_and_a_missing_or_silent_model_says_nothing() {
    let (state, _dir) = test_state();
    let said = "Vous : Alfred, envoie le plan à Camille";
    assert_eq!(read(&state, said).await, None, "sans modèle");
    set_fake(&state, Arc::new(|text, question| Ok(fake(text, question))));
    assert_eq!(read(&state, said).await, None, "rien d’appris");
    crate::kernel::blocking::run(|| super::super::fit::fit(&state, ID)).unwrap();
    assert_eq!(read(&state, said).await, Some(Choice::Request));
    assert_eq!(read(&state, "Vous : Il fait beau").await, Some(Choice::Rest));

    set_fake(
        &state,
        Arc::new(|text, question| {
            std::thread::sleep(Duration::from_secs(4));
            Ok(fake(text, question))
        }),
    );
    let started = Instant::now();
    assert_eq!(read(&state, "Vous : une phrase jamais lue").await, None);
    assert!(started.elapsed() < WAIT + Duration::from_secs(1), "{:?}", started.elapsed());
}
