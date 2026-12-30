//! Les noms que la reconnaissance vocale doit savoir écrire : les personnes dont Alfred connaît la voix, les agents et
//! les modules de l’espace. Tout vient du poste et reste sur le poste ; rien à régler.
//!
//! Mesuré avec Parakeet Ultra sur des phrases de synthèse : 18 noms propres justes sur 64 sans la liste, 34 avec ; noms
//! ou prénoms seuls, 14 sur 56 puis 32. Sur 32 minutes de vraies réunions sans ces noms, le texte ne change pas (cinq
//! mots au plus, dans un bruit de café), et le temps non plus. Whisper, lui, mettrait presque deux fois plus de temps :
//! le processus de dictée ne donne la liste qu’à Parakeet (`stt_worker`).

use std::collections::HashSet;

use crate::kernel::state::AppState;

/// Au-delà, les noms suivants sont laissés : 238 ont été mesurés sans effet sur le reste du texte.
const MAX_TERMS: usize = 240;
/// Un mot plus court (« Le », « Bay ») ressemble à trop d’autres pour être soufflé seul.
const MIN_WORD: usize = 4;

/// Les noms connus sur ce poste, les personnes d’abord. Lit la base et l’espace : hors du fil asynchrone. Une lecture
/// en panne laisse seulement ses noms de côté, la dictée n’en dépend pas.
pub fn known(state: &AppState) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    match state.port::<dyn crate::meetings::api::Voices>().names(state) {
        Ok(voices) => names.extend(voices),
        Err(error) => log::warn!("Dictée : noms des voix connues non lus : {}", error.message),
    }
    match state.port::<dyn crate::agents::api::Roster>().all(state) {
        Ok(agents) => names.extend(agents.into_iter().map(|agent| agent.definition.name)),
        Err(error) => log::warn!("Dictée : noms des agents non lus : {}", error.message),
    }
    if let Some(space) = state.try_space() {
        match space.module_summaries() {
            Ok((modules, _)) => names.extend(modules.into_iter().map(|module| module.name)),
            Err(error) => log::warn!("Dictée : noms des modules non lus : {}", error.message),
        }
    }
    terms(&names)
}

/// Chaque nom entier, puis chacun de ses mots (on dit souvent le prénom seul), sans doublon.
pub fn terms(names: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for name in names {
        let words: Vec<&str> = name.split_whitespace().collect();
        let long = |word: &&str| word.chars().filter(|c| c.is_alphabetic()).count() >= MIN_WORD;
        let alone = words.iter().filter(|word| words.len() > 1 && long(word)).map(|word| word.to_string());
        for term in std::iter::once(words.join(" ")).filter(|term| term.chars().filter(|c| c.is_alphabetic()).count() >= 3).chain(alone) {
            if out.len() < MAX_TERMS && seen.insert(term.to_lowercase()) {
                out.push(term);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_given_whole_then_word_by_word() {
        let names = ["Yannick  Le Bihan", "Siobhan", "siobhan", "Al", ""].map(String::from);
        assert_eq!(terms(&names), ["Yannick Le Bihan", "Yannick", "Bihan", "Siobhan"]);
        let many: Vec<String> = (0..500).map(|i| format!("Personne{i}")).collect();
        assert_eq!(terms(&many).len(), MAX_TERMS);
    }

    #[test]
    fn known_voices_and_agents_are_among_the_names() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(dir.path()).unwrap();
        crate::meetings::tests::remember_voice(&state, "Nadège Kerouédan");
        let names = known(&state);
        assert_eq!(names[..3], ["Nadège Kerouédan", "Nadège", "Kerouédan"]);
        assert!(names.iter().any(|name| name == "Alfred"), "{names:?}");
    }
}
