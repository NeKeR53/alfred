//! Le temps de chaque mot d’un passage (AP-186), gardé avec lui. En direct, la séparation des voix coupe aux mots, sans
//! retranscrire. À la fin, elle retranscrit d’abord les morceaux, puis coupe aux mots les seules répliques courtes : la
//! retranscription rattrape des phrases que la coupe seule perdait. Les mots ne valent que s’ils redisent exactement le texte du passage : un texte changé les ignore.

use crate::meetings::diarize::cluster::MIN_SPLIT_SPEECH;
use crate::meetings::providers::Turn;
use crate::voice::api::Word;

/// Quand plusieurs voix parlent sur un mot, celles qui en couvrent au moins cette part de la mieux placée restent
/// candidates : la voix du mot d’avant l’emporte parmi elles (mesuré : moins de mots faux que la plus longue seule).
const AS_MUCH: f64 = 0.5;
/// Un mot hors de tout tour va à la voix la plus proche, à moins de ces secondes (comme un passage).
const NEAR: f64 = 2.0;

/// Les mots disent exactement ce texte, un par un.
pub fn matches(text: &str, words: &[Word]) -> bool {
    !words.is_empty() && text.split_whitespace().eq(words.iter().map(|word| word.2.as_str()))
}

/// Les mots d’un son transcrit, placés dans la réunion (`offset_ms` : le début du son). Vide quand ils ne redisent pas
/// le texte : le passage se traite alors sans eux.
pub fn placed(text: &str, words: Vec<Word>, offset_ms: u64) -> Vec<Word> {
    if !matches(text, &words) {
        return Vec::new();
    }
    words.into_iter().map(|Word(start, end, word)| Word(start + offset_ms, end + offset_ms, word)).collect()
}

fn seconds(ms: u64) -> f64 {
    ms as f64 / 1000.0
}

/// La voix d’un mot : celle qui parle à cet instant, sinon la plus proche.
fn voice_at(turns: &[Turn], word: &Word, before: Option<usize>) -> Option<usize> {
    let (start, end) = (seconds(word.0), seconds(word.1));
    let middle = (start + end) / 2.0;
    let mut shared: Vec<(usize, f64)> = Vec::new();
    for turn in turns {
        let common = turn.end.min(end) - turn.start.max(start);
        if common <= 0.0 && !(turn.start <= middle && middle <= turn.end) {
            continue;
        }
        let common = common.max(1e-4);
        match shared.iter_mut().find(|(speaker, _)| *speaker == turn.speaker) {
            Some((_, most)) => *most = most.max(common),
            None => shared.push((turn.speaker, common)),
        }
    }
    if let Some(&(best, most)) = shared.iter().max_by(|a, b| a.1.total_cmp(&b.1)) {
        let held = before.filter(|before| shared.iter().any(|&(speaker, common)| speaker == *before && common >= AS_MUCH * most));
        return Some(held.unwrap_or(best));
    }
    turns
        .iter()
        .map(|turn| (turn.speaker, (turn.start - end).max(start - turn.end)))
        .filter(|(_, gap)| *gap < NEAR)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(speaker, _)| speaker)
}

/// La voix de chaque mot. Un mot loin de tout tour suit son voisin ; `None` partout sans aucun tour proche.
fn voices(turns: &[Turn], words: &[Word]) -> Vec<Option<usize>> {
    let mut before = None;
    let mut voices: Vec<Option<usize>> = words
        .iter()
        .map(|word| {
            let voice = voice_at(turns, word, before);
            before = voice.or(before);
            voice
        })
        .collect();
    for i in 1..voices.len() {
        voices[i] = voices[i].or(voices[i - 1]);
    }
    for i in (0..voices.len().saturating_sub(1)).rev() {
        voices[i] = voices[i].or(voices[i + 1]);
    }
    voices
}

/// Après la retranscription des morceaux, il ne reste à couper que les répliques trop courtes pour elle : une suite de
/// mots d’une autre voix que celle du passage ne se garde que si un de ses mots tombe en entier dans un tour court de
/// cette voix. Les autres restent avec le passage.
fn short_replies(turns: &[Turn], words: &[Word], voices: &mut [Option<usize>]) {
    let main = speaker(turns, words);
    let clear = |word: &Word, voice: Option<usize>| {
        turns.iter().any(|turn| Some(turn.speaker) == voice && turn.end - turn.start < MIN_SPLIT_SPEECH && turn.start <= seconds(word.0) && seconds(word.1) <= turn.end)
    };
    let mut from = 0;
    for i in 1..=words.len() {
        if i < words.len() && voices[i] == voices[from] {
            continue;
        }
        if voices[from] != main && !words[from..i].iter().any(|word| clear(word, voices[from])) {
            voices[from..i].fill(main);
        }
        from = i;
    }
}

/// La voix d’un passage d’après ses mots : celle qui en dit le plus longtemps.
pub fn speaker(turns: &[Turn], words: &[Word]) -> Option<usize> {
    let mut said: Vec<(usize, u64)> = Vec::new();
    for (word, voice) in words.iter().zip(voices(turns, words)) {
        let Some(voice) = voice else { continue };
        let length = word.1.saturating_sub(word.0).max(1);
        match said.iter_mut().find(|(speaker, _)| *speaker == voice) {
            Some((_, total)) => *total += length,
            None => said.push((voice, length)),
        }
    }
    said.into_iter().max_by_key(|&(speaker, total)| (total, std::cmp::Reverse(speaker))).map(|(speaker, _)| speaker)
}

/// Où couper entre deux mots de deux voix : au milieu de ce qui sépare la fin du tour de la première et le début du
/// tour de la seconde, sans sortir du silence entre les deux mots. Un mot que la transcription n’a pas écrit tombe ainsi
/// du côté de sa voix.
fn cut(turns: &[Turn], last: &Word, first: &Word, before: usize, after: usize) -> u64 {
    let (from, to) = (last.1, first.0);
    if to <= from {
        return (from + to) / 2;
    }
    let ms = |seconds: f64| (seconds * 1000.0).round() as u64;
    let ends = turns.iter().filter(|turn| turn.speaker == before && ms(turn.start) <= from && ms(turn.end) > last.0).map(|turn| ms(turn.end)).min();
    let starts = turns.iter().filter(|turn| turn.speaker == after && ms(turn.end) >= to && ms(turn.start) < first.1).map(|turn| ms(turn.start)).max();
    (ends.map_or(from, |end| end.clamp(from, to)) + starts.map_or(to, |start| start.clamp(from, to))) / 2
}

/// Les morceaux d’un passage `[start, end]` (ms) dont les mots changent de voix : `(début, fin, texte)`, bout à bout.
/// Vide quand une seule voix le dit. `short_only` : seules les répliques courtes se coupent ([`short_replies`]).
pub fn pieces(turns: &[Turn], words: &[Word], start: u64, end: u64, short_only: bool) -> Vec<(u64, u64, String)> {
    let mut voices = voices(turns, words);
    if short_only {
        short_replies(turns, words, &mut voices);
    }
    let mut parts = Vec::new();
    let (mut from, mut first) = (start, 0);
    for i in 1..=words.len() {
        if i < words.len() && voices[i] == voices[i - 1] {
            continue;
        }
        let to = match (words.get(i), voices[i - 1], voices.get(i).copied().flatten()) {
            (Some(next), Some(before), Some(after)) => cut(turns, &words[i - 1], next, before, after).clamp(from, end),
            _ => end,
        };
        parts.push((from, to, words[first..i].iter().map(|word| word.2.as_str()).collect::<Vec<_>>().join(" ")));
        (from, first) = (to, i);
    }
    if parts.len() < 2 {
        parts.clear();
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str) -> Word {
        Word(100, 200, text.into())
    }

    fn turn(start: f64, end: f64, speaker: usize) -> Turn {
        Turn { start, end, speaker }
    }

    fn said(words: &[(u64, u64, &str)]) -> Vec<Word> {
        words.iter().map(|&(start, end, text)| Word(start, end, text.into())).collect()
    }

    fn texts(parts: &[(u64, u64, String)]) -> Vec<&str> {
        parts.iter().map(|part| part.2.as_str()).collect()
    }

    /// Un « oui » d’une autre personne, sous une seconde, a son passage ; la coupe suit les tours.
    #[test]
    fn a_short_reply_gets_its_own_passage() {
        let turns = [turn(0.0, 2.0, 0), turn(2.3, 2.8, 1), turn(3.4, 6.0, 0)];
        let words = said(&[(200, 900, "Tu"), (900, 1_900, "viens ?"), (2_350, 2_750, "Oui."), (3_500, 4_000, "Parfait.")]);
        let parts = pieces(&turns, &words, 0, 6_000, false);
        assert_eq!(texts(&parts), ["Tu viens ?", "Oui.", "Parfait."]);
        assert_eq!(parts.iter().map(|p| (p.0, p.1)).collect::<Vec<_>>(), [(0, 2_150), (2_150, 3_100), (3_100, 6_000)]);
        // Chaque morceau, repris seul avec les mêmes tours, reste entier.
        assert!(pieces(&turns, &said(&[(2_350, 2_750, "Oui.")]), 2_150, 3_100, false).is_empty());
        assert_eq!(speaker(&turns, &said(&[(2_350, 2_750, "Oui.")])), Some(1));
    }

    /// Deux voix sur un mot : celle du mot d’avant le garde ; une frontière floue ne hache pas la phrase.
    #[test]
    fn a_word_under_two_voices_stays_with_the_sentence() {
        let turns = [turn(0.0, 3.0, 0), turn(1.0, 1.6, 1)];
        let words = said(&[(200, 900, "je"), (1_100, 1_500, "reviens"), (2_000, 2_500, "demain")]);
        assert!(pieces(&turns, &words, 0, 3_000, false).is_empty());
        assert_eq!(speaker(&turns, &words), Some(0));
    }

    /// Un mot hors de tout tour va à la voix proche, ou suit son voisin ; sans tour proche, pas de voix.
    #[test]
    fn a_word_outside_every_turn_follows_the_closest_voice() {
        let turns = [turn(1.0, 2.0, 0), turn(8.0, 9.0, 1)];
        assert_eq!(speaker(&turns, &said(&[(2_500, 2_800, "bon")])), Some(0));
        assert_eq!(speaker(&turns, &said(&[(5_000, 5_200, "euh")])), None);
        assert!(pieces(&turns, &said(&[(1_200, 1_800, "bon"), (5_000, 5_200, "euh")]), 0, 6_000, false).is_empty());
    }

    /// Après la retranscription, seule une réplique courte, dont un mot tient en entier dans son tour, se coupe encore.
    #[test]
    fn after_retranscription_only_short_replies_are_cut() {
        let turns = [turn(0.0, 2.0, 0), turn(2.3, 2.8, 1), turn(3.4, 6.0, 0)];
        let words = said(&[(200, 900, "Tu"), (900, 1_900, "viens ?"), (2_350, 2_750, "Oui."), (3_500, 4_000, "Parfait.")]);
        assert_eq!(texts(&pieces(&turns, &words, 0, 6_000, true)), ["Tu viens ?", "Oui.", "Parfait."]);
        // Un tour long de l’autre voix : la retranscription l’aurait déjà coupé.
        let long = [turn(0.0, 2.0, 0), turn(2.3, 3.6, 1)];
        let words = said(&[(200, 1_900, "Tu viens ?"), (2_350, 2_750, "Oui.")]);
        assert!(pieces(&long, &words, 0, 4_000, true).is_empty());
        assert_eq!(pieces(&long, &words, 0, 4_000, false).len(), 2);
        // Un mot à cheval sur le bord d’un tour court ne suffit pas.
        let edge = [turn(0.0, 2.0, 0), turn(2.5, 3.0, 1)];
        assert!(pieces(&edge, &said(&[(200, 1_900, "Tu viens ?"), (2_300, 2_750, "Oui.")]), 0, 4_000, true).is_empty());
    }

    #[test]
    fn words_are_kept_only_when_they_say_the_text() {
        let words = vec![word("Oui,"), word("d’accord.")];
        assert_eq!(placed("Oui, d’accord.", words.clone(), 1_000), vec![Word(1_100, 1_200, "Oui,".into()), Word(1_100, 1_200, "d’accord.".into())]);
        assert!(placed("Oui, d’accord !", words.clone(), 0).is_empty());
        assert!(placed("Oui,", words, 0).is_empty());
        assert!(placed("", Vec::new(), 0).is_empty());
    }
}
