//! Le son d’une voix de la bibliothèque (AP-169) : ce que vaut un enregistrement, et ce qui en est gardé.

use serde::Serialize;

/// Échantillons par seconde d’une voix.
pub(super) const RATE: u32 = 24_000;

/// Sous cette durée utile, la voix est refusée ; sous la seconde, elle est un peu courte.
pub(super) const TOO_SHORT: f32 = 5.0;

const SHORT: f32 = 10.0;

/// Un import garde au plus ce passage.
pub(super) const LONGEST: f32 = 20.0;

/// Une image d’analyse : 20 ms.
const FRAME: usize = RATE as usize / 50;

/// Gardé avant et après la parole : 200 ms.
pub(super) const MARGIN: usize = RATE as usize / 5;

/// Ce que vaut un enregistrement : sa durée utile, son verdict et ce qui le gêne. L’interface écrit les phrases.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Check {
    pub seconds: f32,
    /// `tooShort` (refusé), `short` ou `good`.
    pub quality: &'static str,
    /// `low`, `clipped`, `noisy` : des avis, l’ajout reste possible.
    pub warnings: Vec<&'static str>,
}

struct Frames {
    levels: Vec<f32>,
    /// Bruit de fond : le niveau des images les plus calmes.
    noise: f32,
    /// Niveau de la parole : celui des images fortes.
    loud: f32,
    threshold: f32,
}

impl Frames {
    fn of(samples: &[f32]) -> Self {
        let levels: Vec<f32> = samples.chunks(FRAME).map(rms).collect();
        let mut sorted = levels.clone();
        sorted.sort_by(f32::total_cmp);
        let at = |part: usize| sorted.get(sorted.len().saturating_sub(1) * part / 100).copied().unwrap_or(0.0);
        let (noise, loud) = (at(5), at(95));
        // Entre le bruit et la parole, sans dépasser la moitié de la parole : un son continu reste de la parole.
        let threshold = (noise * 3.0).min(loud * 0.5).max(loud * 0.1).max(0.002);
        Self { levels, noise, loud, threshold }
    }

    fn speaks(&self, frame: usize) -> bool {
        self.levels[frame] > self.threshold
    }

    /// De la première à la dernière image de parole, en échantillons.
    fn speech(&self, length: usize) -> Option<(usize, usize)> {
        let first = (0..self.levels.len()).find(|frame| self.speaks(*frame))?;
        let last = (0..self.levels.len()).rev().find(|frame| self.speaks(*frame))?;
        Some((first * FRAME, ((last + 1) * FRAME).min(length)))
    }

    /// Niveau efficace des seules images de parole.
    fn spoken_level(&self) -> f32 {
        let spoken: Vec<f32> = (0..self.levels.len()).filter(|frame| self.speaks(*frame)).map(|frame| self.levels[frame]).collect();
        rms(&spoken)
    }
}

pub(super) fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32).sqrt()
}

/// Contrôle un son mono à 24 kHz, tel qu’il vient du micro ou du fichier.
pub fn check(samples: &[f32]) -> Check {
    let frames = Frames::of(samples);
    let seconds = frames.speech(samples.len()).map_or(0.0, |(from, to)| (to - from) as f32 / RATE as f32);
    let quality = match seconds {
        seconds if seconds < TOO_SHORT => "tooShort",
        seconds if seconds < SHORT => "short",
        _ => "good",
    };
    let mut warnings = Vec::new();
    // −40 dBFS.
    if seconds > 0.0 && frames.spoken_level() < 0.01 {
        warnings.push("low");
    }
    if samples.iter().filter(|sample| sample.abs() >= 0.99).count() * 1000 > samples.len() {
        warnings.push("clipped");
    }
    // Moins de 16 dB entre la parole et le silence.
    if seconds > 0.0 && frames.noise > 0.0 && frames.loud / frames.noise < 6.0 {
        warnings.push("noisy");
    }
    Check { seconds, quality, warnings }
}

/// Silences retirés au début et à la fin (200 ms gardées), niveau ramené vers −20 dBFS sans saturer.
pub fn process(samples: &[f32]) -> Vec<f32> {
    let frames = Frames::of(samples);
    let Some((from, to)) = frames.speech(samples.len()) else { return Vec::new() };
    let kept = &samples[from.saturating_sub(MARGIN)..(to + MARGIN).min(samples.len())];
    let peak = kept.iter().fold(0.0f32, |peak, sample| peak.max(sample.abs()));
    let gain = (0.1 / frames.spoken_level().max(1e-6)).min(0.98 / peak.max(1e-6)).min(30.0);
    kept.iter().map(|sample| sample * gain).collect()
}

/// Le meilleur passage continu de 20 s au plus : coupé au milieu d’un silence, jamais au milieu d’un mot.
pub fn best_passage(samples: &[f32]) -> std::ops::Range<usize> {
    let longest = (LONGEST * RATE as f32) as usize;
    let frames = Frames::of(samples);
    let Some((from, to)) = frames.speech(samples.len()) else { return 0..samples.len().min(longest) };
    if to - from <= longest - 2 * MARGIN {
        return from.saturating_sub(MARGIN)..(to + MARGIN).min(samples.len());
    }
    // Les milieux des silences d’au moins 160 ms, et les deux bords.
    let mut cuts = vec![0];
    let mut quiet = 0;
    for frame in 0..frames.levels.len() {
        if frames.speaks(frame) {
            if quiet >= 8 {
                cuts.push((frame - quiet / 2) * FRAME);
            }
            quiet = 0;
        } else {
            quiet += 1;
        }
    }
    cuts.push(samples.len());
    let mut spoken = vec![0usize];
    for frame in 0..frames.levels.len() {
        spoken.push(spoken[frame] + usize::from(frames.speaks(frame)));
    }
    let count = |at: usize| spoken[(at / FRAME).min(frames.levels.len())];
    let mut best = (0, 0..0);
    for (index, start) in cuts.iter().enumerate() {
        for end in cuts[index + 1..].iter().take_while(|end| **end - *start <= longest) {
            let said = count(*end) - count(*start);
            if said > best.0 {
                best = (said, *start..*end);
            }
        }
    }
    // Aucun silence utile (5 s de parole au moins) : l’image la plus calme des dernières secondes du passage.
    if best.0 * FRAME < (TOO_SHORT * RATE as f32) as usize {
        let start = from.saturating_sub(MARGIN);
        let (low, high) = ((start + longest * 3 / 4) / FRAME, (start + longest) / FRAME);
        let quietest = (low..high.min(frames.levels.len())).min_by(|a, b| frames.levels[*a].total_cmp(&frames.levels[*b]));
        return start..quietest.map_or((start + longest).min(samples.len()), |frame| frame * FRAME);
    }
    best.1
}
