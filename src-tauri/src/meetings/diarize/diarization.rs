//! Ce qu’une séparation des voix rend : des tours de parole et leurs locuteurs ; et qui sait la faire.

use std::path::Path;

use super::source::Source;
use crate::kernel::error::AppResult;
use crate::voice::api::BoxFuture;

/// Un tour de parole : de `start` à `end` (secondes), par le locuteur `speaker` (numéro propre à la réunion).
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub start: f64,
    pub end: f64,
    pub speaker: usize,
}

/// Le résultat d’une diarisation : les tours, et l’empreinte de voix moyenne de chaque locuteur (vide quand le service
/// n’en donne pas : la voix ne pourra alors pas être reconnue d’une réunion à l’autre).
#[derive(Clone, Debug, Default)]
pub struct Diarization {
    pub turns: Vec<Turn>,
    pub embeddings: Vec<Vec<f32>>,
    /// Piste de chaque locuteur (voir [`Source`]) ; vide quand le séparateur ne lit que le son entier.
    pub sources: Vec<Source>,
}

impl Diarization {
    /// Un locuteur peut-il parler sur cette piste ? Une voix de la visio ne parle jamais dans la piste du micro, et
    /// l’inverse. Piste ou source inconnue : oui.
    fn speaks_on(&self, speaker: usize, track: Option<usize>) -> bool {
        let source = self.sources.get(speaker).copied().unwrap_or_default();
        track.is_none_or(|track| !source.conflicts(Source::of_track(track)))
    }

    /// Les tours de parole d’une piste.
    pub fn turns_on(&self, track: Option<usize>) -> Vec<Turn> {
        self.turns.iter().filter(|turn| self.speaks_on(turn.speaker, track)).cloned().collect()
    }

    /// Le locuteur d’un passage de cette piste (secondes) : celui des tours, ou la seule voix de la piste quand la
    /// séparation n’a pas vu un mot trop court.
    pub fn speaker_of(&self, turns: &[Turn], track: Option<usize>, start: f64, end: f64) -> Option<usize> {
        speaker_of(turns, start, end).or_else(|| {
            let source = Source::of_track(track?);
            let mut voices = (0..self.sources.len()).filter(|&s| self.sources[s] == source && self.turns.iter().any(|turn| turn.speaker == s));
            voices.next().filter(|_| voices.next().is_none())
        })
    }
}

/// Qui sépare les locuteurs d’un WAV 16 kHz mono. `participants` : le nombre de personnes, s’il est connu (un
/// service distant l’ignore).
pub trait Diarizer: Send + Sync {
    fn diarize<'a>(&'a self, wav: &'a Path, participants: Option<usize>, progress: &'a (dyn Fn(f32) + Send + Sync)) -> BoxFuture<'a, AppResult<Diarization>>;
}

/// Le locuteur d’un passage : celui qui y parle le plus longtemps ; à défaut, le tour le plus proche à moins de 2 s.
pub fn speaker_of(turns: &[Turn], start: f64, end: f64) -> Option<usize> {
    let mut overlap: Vec<(usize, f64)> = Vec::new();
    for turn in turns {
        let shared = turn.end.min(end) - turn.start.max(start);
        if shared > 0.0 {
            match overlap.iter_mut().find(|(s, _)| *s == turn.speaker) {
                Some((_, total)) => *total += shared,
                None => overlap.push((turn.speaker, shared)),
            }
        }
    }
    if let Some((speaker, _)) = overlap.iter().max_by(|a, b| a.1.total_cmp(&b.1)) {
        return Some(*speaker);
    }
    turns
        .iter()
        .map(|turn| (turn.speaker, (turn.start - end).max(start - turn.end)))
        .filter(|(_, gap)| *gap < 2.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(speaker, _)| speaker)
}
