//! Un récit pendant une conversation continue (AP-171) : le micro reste ouvert, et ce qu’il rend se trie par le texte.
//!
//! Sur des haut-parleurs, la voix d’Alfred revient dans le micro (ce que l’annuleur d’écho laisse) et dans le son du
//! système. Masquer le micro empêcherait de l’interrompre. Une phrase faite pour l’essentiel des mots de l’étape dite,
//! ou de celle d’avant, est donc l’écho ; un ordre reconnu en entier passe, sauf si ces mêmes mots y sont.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::live::{self, Sentence};
use super::{consent, Phase, Pill};
use crate::meetings::diarize::cluster::cosine;
use crate::state::AppState;

/// Après la voix, sa transcription peut encore arriver.
const LINGERS: Duration = Duration::from_secs(12);
/// Part des mots retrouvés, dans l’ordre, au-delà de laquelle la phrase est l’écho.
const ECHOED: f32 = 0.65;
/// Part des suites de trois lettres retrouvées : l’écho dont les mots sont coupés ou collés autrement.
const ALIKE: f32 = 0.75;

/// Ce qu’est une phrase entendue devant un récit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Over {
    /// La voix d’Alfred, ou un bruit : rien.
    Echo,
    /// Un ordre reconnu : ces mots.
    Order(String),
    /// Quelqu’un parle.
    Speech,
}

/// Les deux dernières phrases dites, et quand la voix les a finies.
static TOLD: Mutex<VecDeque<(String, Option<Instant>)>> = Mutex::new(VecDeque::new());

fn memory() -> std::sync::MutexGuard<'static, VecDeque<(String, Option<Instant>)>> {
    TOLD.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(super) fn saying(phrase: &str) {
    let mut told = memory();
    told.push_back((phrase.to_string(), None));
    while told.len() > 2 {
        told.pop_front();
    }
}

pub(super) fn said() {
    if let Some(last) = memory().back_mut() {
        last.1 = Some(Instant::now());
    }
}

/// Les phrases que le micro peut encore rendre.
pub(super) fn told() -> Vec<String> {
    let told = memory();
    let fresh = told.back().is_some_and(|(_, ended)| ended.is_none_or(|ended| ended.elapsed() < LINGERS));
    told.iter().filter(|_| fresh).map(|(phrase, _)| phrase.clone()).collect()
}

fn like(a: &str, b: &str) -> bool {
    a == b || consent::close(a, b)
}

/// Les mots à la suite dans une des phrases dites.
fn contained(words: &[String], told: &[Vec<String>]) -> bool {
    !words.is_empty() && told.iter().any(|phrase| phrase.windows(words.len()).any(|part| part.iter().zip(words).all(|(a, b)| like(a, b))))
}

/// Part des mots retrouvés dans le même ordre.
fn in_order(words: &[String], told: &[String]) -> f32 {
    let mut row = vec![0usize; told.len() + 1];
    for word in words {
        let mut corner = 0;
        for (at, known) in told.iter().enumerate() {
            let above = row[at + 1];
            row[at + 1] = if like(word, known) { corner + 1 } else { above.max(row[at]) };
            corner = above;
        }
    }
    row[told.len()] as f32 / words.len().max(1) as f32
}

fn alike(words: &[String], told: &[String]) -> f32 {
    let letters = |words: &[String]| words.concat().chars().collect::<Vec<_>>();
    let (said, told) = (letters(words), letters(told));
    let parts = said.windows(3).count();
    let found = said.windows(3).filter(|part| told.windows(3).any(|known| known == *part)).count();
    if parts == 0 { 0.0 } else { found as f32 / parts as f32 }
}

/// Trie `text`. `told` : les phrases dites (vide : la voix s’est tue depuis longtemps). `order` : la phrase est-elle un
/// ordre du récit, en entier ?
pub(super) fn judge(text: &str, told: &[String], order: impl Fn(&str) -> bool) -> Over {
    let words = consent::plain(text);
    let phrases: Vec<Vec<String>> = told.iter().map(|phrase| consent::plain(phrase)).collect();
    let all: Vec<String> = phrases.concat();
    if words.is_empty() {
        return Over::Echo;
    }
    if order(text) {
        return if contained(&words, &phrases) { Over::Echo } else { Over::Order(text.to_string()) };
    }
    if !all.is_empty() {
        // L’écho et l’ordre transcrits d’un bloc : « … le projet avance pause ».
        let tokens: Vec<&str> = text.split_whitespace().collect();
        let glued = (1..tokens.len()).flat_map(|at| [(&tokens[at..], &tokens[..at]), (&tokens[..tokens.len() - at], &tokens[tokens.len() - at..])]);
        for (said, rest) in glued {
            let said = said.join(" ");
            if order(&said) && !contained(&consent::plain(&said), &phrases) && in_order(&consent::plain(&rest.join(" ")), &all) >= ECHOED {
                return Over::Order(said);
            }
        }
        if in_order(&words, &all) >= ECHOED || words.len() >= 3 && alike(&words, &all) >= ALIKE {
            return Over::Echo;
        }
    }
    // Un ou deux mots sans question : un reste d’écho, une toux.
    if words.len() < 3 && !text.trim_end().ends_with('?') { Over::Echo } else { Over::Speech }
}

/// La piste du son du système : ce que disent les autres en visio.
const SYSTEM_TRACK: usize = 1;
/// En dessous de cette ressemblance avec sa voix gardée, ce n’est pas lui.
const NOT_HIM: f32 = 0.35;
/// En dessous de cette durée, un extrait ne donne pas d’empreinte.
const MIN_PRINT_MS: u64 = 1_000;

/// Devant un récit, ou juste après sa voix : ce que cette phrase demande. `None` : une phrase ordinaire. `told` : les
/// phrases dites que le micro peut rendre.
pub(super) fn over_tale(pill: &Pill, sentence: &Sentence, told: &[String]) -> Option<Over> {
    let front = pill.tale_in_front();
    if front.is_none() && told.is_empty() {
        return None;
    }
    match judge(&sentence.text, told, |words| pill.tale_order(words)) {
        Over::Echo if !told.is_empty() || front == Some(true) => Some(Over::Echo),
        // La voix des autres, en visio, ne commande rien.
        _ if sentence.track == SYSTEM_TRACK => None,
        Over::Order(words) => Some(Over::Order(words)),
        Over::Speech if front == Some(true) => Some(Over::Speech),
        _ => None,
    }
}

/// Les mots passent par le chemin ordinaire du récit : un ordre s’applique, une question part, récit en pause.
async fn route(state: &Arc<AppState>, words: &str) {
    let effect = {
        let mut pill = super::pill();
        // Une dictée ou une saisie garde la pastille.
        if matches!(pill.phase, Phase::Listening | Phase::Typing { .. }) {
            return;
        }
        pill.route_heard(words, None)
    };
    super::run(state, effect).await;
}

/// Est-ce la voix d’une autre personne ? Sans empreinte sûre, c’est la sienne. Calcul bloquant.
fn another(state: &AppState, meeting: &str, sentence: &Sentence) -> bool {
    if sentence.end_ms.saturating_sub(sentence.start_ms) < MIN_PRINT_MS {
        return false;
    }
    let user = live::user_name();
    let voices = state.app_db.lock().ok().and_then(|db| crate::meetings::store::voices(&db).ok()).unwrap_or_default();
    let Some(his) = voices.into_iter().find(|voice| live::is_user(&voice.name, &user)) else { return false };
    let range = [[sentence.start_ms * 16, sentence.end_ms * 16]];
    let wav = crate::meetings::audio_path(state, meeting);
    crate::meetings::diarize::print(state, &wav, Some(sentence.track), &range).is_ok_and(|print| cosine(&print, &his.embedding) < NOT_HIM)
}

/// L’entrée de la conversation continue : `true` si la phrase est traitée ici. Rien n’attend la transcription.
pub(super) fn live(state: &Arc<AppState>, meeting: &str, sentence: &Sentence) -> bool {
    let over = over_tale(&super::pill(), sentence, &told());
    let Some(over) = over else { return false };
    let (state, meeting, sentence) = (state.clone(), meeting.to_string(), sentence.clone());
    match over {
        Over::Echo => {}
        Over::Order(words) => super::background(async move { route(&state, &words).await }),
        Over::Speech => {
            // La voix s’arrête d’abord ; qui parle se vérifie ensuite.
            super::pill().tale_barged();
            super::publish(&state, false);
            super::background(async move {
                let other = {
                    let (state, sentence) = (state.clone(), sentence.clone());
                    tokio::task::spawn_blocking(move || another(&state, &meeting, &sentence)).await.unwrap_or(false)
                };
                if other {
                    super::pill().tale_goes_on();
                    return super::publish(&state, false);
                }
                route(&state, &sentence.text).await;
            });
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEFORE: &str = "Voici le chantier.";
    const NOW: &str = "Côté coûts, la maçonnerie dépasse le budget, mais le projet avance.";

    fn order(text: &str) -> bool {
        let said = consent::plain(text).join(" ");
        ["pause", "suivant", "la suivante", "depuis le debut", "le projet avance"].contains(&said.as_str())
    }

    #[test]
    fn what_the_microphone_brings_back_is_sorted_by_its_words() {
        let told = [BEFORE.to_string(), NOW.to_string()];
        let judged = |text: &str| judge(text, &told, order);
        for echo in [NOW, BEFORE, "coté cout la maçonnerie dépasse le budget", "côté coûts la maçonnerie des passes le budget mais le projet avance", "le projet avance", "chantier"] {
            assert_eq!(judged(echo), Over::Echo, "{echo}");
        }
        for (text, words) in [
            ("la maçonnerie dépasse le budget mais le projet avance pause", "pause"),
            ("Pause côté coûts la maçonnerie dépasse", "Pause"),
            ("Pause", "Pause"),
            ("Suivant.", "Suivant."),
            ("Depuis le début", "Depuis le début"),
        ] {
            assert_eq!(judged(text), Over::Order(words.into()), "{text}");
        }
        for question in ["C’est quoi la maçonnerie qui dépasse ?", "Qui paie le surcoût ?", "Pourquoi ?"] {
            assert_eq!(judged(question), Over::Speech, "{question}");
        }
        // Sans voix récente, rien n’est de l’écho.
        assert_eq!(judge("pause", &[], order), Over::Order("pause".into()));
        assert_eq!(judge("le projet avance", &[], order), Over::Order("le projet avance".into()));
    }
}
