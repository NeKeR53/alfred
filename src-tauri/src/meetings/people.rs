//! Qui est vraiment là (AP-173). La séparation des voix donne une voix à chaque son qui dure : un bébé, une télé, un
//! bruit, ou la même personne sur un passage court ou mêlé. Ici, seules les personnes restent :
//!
//! - **Rattacher** : le passage d’une voix sans nom qui ressemble à une personne nommée de la réunion (voix gardée ou
//!   nom donné), plus qu’à sa propre voix, lui revient.
//! - **Participant** : un nom, ou [`PERSON_WORDS`] mots transcrits et une empreinte. Le reste n’est pas quelqu’un : ni
//!   ligne, ni compte ; ses passages vont à la seule personne présente s’ils lui ressemblent, sinon à personne.

use std::collections::{HashMap, HashSet};

use super::diarize::cluster::cosine;

/// Ressemblance à partir de laquelle un passage court revient à une personne nommée. Mesurée sur les enregistrements
/// d’AP-173 : ses passages sont à 0,34 et plus de sa voix gardée, les sons sans parole à 0,29 et moins.
pub(crate) const REJOIN: f32 = 0.30;
/// Mots transcrits qui font d’une voix sans nom un participant.
pub const PERSON_WORDS: usize = 5;

/// Une voix de la réunion.
pub struct Voice {
    pub speaker: i64,
    pub named: bool,
    /// Ses empreintes : celle de la réunion, et la voix gardée qu’elle porte.
    pub prints: Vec<Vec<f32>>,
}

/// Un passage transcrit.
pub struct Passage {
    pub idx: i64,
    pub speaker: Option<i64>,
    pub words: usize,
    /// L’empreinte de ce passage seul, quand elle a été prise.
    pub print: Vec<f32>,
}

/// Ce qui change : les passages qui changent de voix, et les voix qui ne sont pas des personnes.
#[derive(Debug, Default, PartialEq)]
pub struct Settled {
    pub moved: Vec<(i64, Option<i64>)>,
    pub dropped: Vec<i64>,
}

fn likeness(print: &[f32], voice: &Voice) -> f32 {
    voice.prints.iter().filter(|known| !known.is_empty() && !print.is_empty()).map(|known| cosine(print, known)).fold(-1.0, f32::max)
}

/// La personne de `among` qui ressemble le plus à ce passage, au moins à [`REJOIN`].
fn closest<'a>(print: &[f32], among: impl Iterator<Item = &'a Voice>) -> Option<(i64, f32)> {
    among.map(|voice| (voice.speaker, likeness(print, voice))).filter(|(_, likeness)| *likeness >= REJOIN).max_by(|a, b| a.1.total_cmp(&b.1))
}

pub fn settle(voices: &[Voice], passages: &[Passage]) -> Settled {
    let by_number: HashMap<i64, &Voice> = voices.iter().map(|voice| (voice.speaker, voice)).collect();
    let mut to: Vec<Option<i64>> = passages.iter().map(|passage| passage.speaker).collect();
    for (passage, to) in passages.iter().zip(&mut to) {
        let Some(own) = passage.speaker.and_then(|speaker| by_number.get(&speaker)).filter(|voice| !voice.named) else { continue };
        if let Some((known, likeness_known)) = closest(&passage.print, voices.iter().filter(|voice| voice.named)) {
            if likeness_known > likeness(&passage.print, own) {
                *to = Some(known);
            }
        }
    }
    let mut words: HashMap<i64, usize> = HashMap::new();
    for (passage, to) in passages.iter().zip(&to) {
        if let Some(speaker) = to {
            *words.entry(*speaker).or_default() += passage.words;
        }
    }
    let spoke = |voice: &Voice| words.get(&voice.speaker).copied().unwrap_or(0);
    let mut persons: HashSet<i64> = voices
        .iter()
        .filter(|voice| voice.named || (spoke(voice) >= PERSON_WORDS && voice.prints.iter().any(|print| !print.is_empty())))
        .map(|voice| voice.speaker)
        .collect();
    // Trois mots en tout dans la réunion : qui les a dits reste.
    if persons.is_empty() {
        persons = voices.iter().filter(|voice| spoke(voice) > 0).map(|voice| voice.speaker).collect();
    }
    let dropped: Vec<i64> = voices.iter().map(|voice| voice.speaker).filter(|speaker| !persons.contains(speaker)).collect();
    let only = (persons.len() == 1).then(|| persons.iter().next().copied()).flatten();
    for (passage, to) in passages.iter().zip(&mut to) {
        if to.is_some_and(|speaker| dropped.contains(&speaker)) {
            let present = voices.iter().filter(|voice| persons.contains(&voice.speaker));
            // Trop court pour une empreinte : à la seule personne là.
            *to = closest(&passage.print, present).map(|(speaker, _)| speaker).or_else(|| only.filter(|_| passage.print.is_empty()));
        }
    }
    let moved = passages.iter().zip(to).filter(|(passage, to)| passage.speaker != *to).map(|(passage, to)| (passage.idx, to)).collect();
    Settled { moved, dropped }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(speaker: i64, named: bool, print: &[f32]) -> Voice {
        Voice { speaker, named, prints: if print.is_empty() { Vec::new() } else { vec![print.to_vec()] } }
    }

    fn passage(idx: i64, speaker: i64, words: usize, print: &[f32]) -> Passage {
        Passage { idx, speaker: Some(speaker), words, print: print.to_vec() }
    }

    #[test]
    fn a_baby_and_a_mixed_voice_leave_one_person() {
        let me = [1.0, 0.0, 0.0];
        let baby = [0.0, 1.0, 0.0];
        let mixed = [0.0, 0.9, 0.1];
        // Moi (nommé), une voix mêlée où je dis une phrase, le bébé sans un mot.
        let voices = [voice(2, true, &me), voice(0, false, &mixed), voice(1, false, &baby)];
        let passages = [passage(0, 2, 8, &me), passage(1, 0, 5, &[0.6, 0.3, 0.7]), passage(2, 0, 2, &baby), passage(3, 0, 1, &[])];
        let settled = settle(&voices, &passages);
        assert_eq!(settled.dropped, [0, 1]);
        assert_eq!(settled.moved, [(1, Some(2)), (2, None), (3, Some(2))]);
    }

    #[test]
    fn real_people_stay_and_nobody_takes_their_words() {
        let paul = [0.0, 1.0, 0.0];
        let anne = [0.0, 0.0, 1.0];
        let me = [1.0, 0.0, 0.0];
        let voices = [voice(0, true, &me), voice(1, false, &paul), voice(2, false, &anne)];
        // Paul me ressemble un peu : plus à lui-même, il reste lui.
        let passages = [passage(0, 0, 10, &me), passage(1, 1, 12, &[0.36, 0.93, 0.0]), passage(2, 2, 6, &anne)];
        assert_eq!(settle(&voices, &passages), Settled::default());
        // Sans personne qui ait assez parlé, qui a parlé reste.
        let short = [voice(0, false, &paul), voice(1, false, &anne)];
        assert_eq!(settle(&short, &[passage(0, 0, 3, &paul)]), Settled { moved: Vec::new(), dropped: vec![1] });
    }
}
