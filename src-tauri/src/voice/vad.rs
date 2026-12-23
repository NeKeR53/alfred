//! Détection de la voix sur le flux du micro (AP-12, conversation vocale continue) : où commence une phrase, où elle
//! finit (un silence assez long), et quand plus personne ne parle.
//!
//! Énergie par trame de 20 ms, comparée au bruit de fond de la pièce, appris en continu. Une phrase commence après
//! 60 ms de voix (un clic ne compte pas) et garde les 300 ms d’avant (la première syllabe n’est pas coupée). Elle finit
//! après `end_silence_ms` sans voix ; une phrase de moins de 250 ms de voix est oubliée (toux, porte). Rien n’est
//! gardé hors de la phrase en cours : l’audio d’avant ne vit que dans le tampon de 300 ms.

use std::collections::VecDeque;

use super::audio::SAMPLE_RATE;

/// Trame d’analyse : 20 ms.
const FRAME: usize = SAMPLE_RATE as usize / 50;
const FRAME_MS: u32 = 20;
/// Voix tenue avant qu’une phrase commence.
const ONSET_FRAMES: u32 = 3;
/// Audio gardé avant le début d’une phrase.
const PREROLL: usize = SAMPLE_RATE as usize * 3 / 10;
/// Silence gardé après la fin d’une phrase.
const TAIL: usize = SAMPLE_RATE as usize / 5;
/// Voix minimale d’une phrase.
const MIN_SPEECH_MS: u32 = 250;
/// Une phrase sans fin (bruit continu) part au plus tard après ce temps.
const MAX_UTTERANCE_MS: u32 = 30_000;
/// Silence à partir duquel la phrase est peut-être finie (`Endpointer::pausing`) : bien avant celui qui la finit.
const PAUSE_MS: u32 = 200;
/// Apprentissage du bruit de fond à l’ouverture : aucune phrase ne commence avant.
const CALIBRATION_FRAMES: u32 = 10;
/// Seuil absolu : en deçà, jamais de la voix (micro coupé, pièce calme).
const MIN_LEVEL: f32 = 0.012;
/// La voix dépasse le bruit de fond de ce facteur ; une fois la phrase commencée, de `KEEP_FACTOR` seulement.
const START_FACTOR: f32 = 3.0;
const KEEP_FACTOR: f32 = 2.0;

/// Réglages de la détection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Endpointing {
    /// Silence qui finit une phrase.
    pub end_silence_ms: u32,
    /// Silence sans aucune phrase qui finit la conversation.
    pub idle_ms: u32,
}

/// Ce que la détection voit dans les échantillons donnés.
#[derive(Debug, Clone, PartialEq)]
pub enum VadEvent {
    /// Une phrase commence (sert à couper la voix d’Alfred).
    Started,
    /// Une phrase est finie : son audio, 300 ms d’avant et 200 ms d’après compris.
    Utterance(Vec<f32>),
    /// Personne n’a parlé pendant `idle_ms`.
    Idle,
}

/// Détecteur de phrases, nourri d’échantillons 16 kHz mono dans l’ordre.
pub struct Endpointer {
    config: Endpointing,
    noise: f32,
    calibrated: u32,
    frame: Vec<f32>,
    preroll: VecDeque<f32>,
    /// Trames de voix qui précèdent un début pas encore confirmé.
    onset: Vec<f32>,
    onset_frames: u32,
    /// Phrase en cours.
    speech: Option<Vec<f32>>,
    voiced_ms: u32,
    silence_ms: u32,
    utterance_ms: u32,
    quiet_ms: u32,
}

fn rms(frame: &[f32]) -> f32 {
    (frame.iter().map(|sample| sample * sample).sum::<f32>() / frame.len().max(1) as f32).sqrt()
}

impl Endpointer {
    pub fn new(config: Endpointing) -> Self {
        Self {
            config,
            noise: 0.0,
            calibrated: 0,
            frame: Vec::with_capacity(FRAME),
            preroll: VecDeque::with_capacity(PREROLL),
            onset: Vec::new(),
            onset_frames: 0,
            speech: None,
            voiced_ms: 0,
            silence_ms: 0,
            utterance_ms: 0,
            quiet_ms: 0,
        }
    }

    /// Une phrase est-elle en cours ?
    #[cfg(test)]
    pub fn in_speech(&self) -> bool {
        self.speech.is_some()
    }

    /// L’utilisateur vient de se taire : la phrase est peut-être finie, sans que ce soit encore sûr.
    pub fn pausing(&self) -> bool {
        self.speech.is_some() && self.silence_ms >= PAUSE_MS
    }

    /// Repart d’un silence : phrase en cours oubliée, compteur d’inactivité remis à zéro. Le bruit appris reste.
    pub fn reset(&mut self) {
        self.frame.clear();
        self.preroll.clear();
        self.onset.clear();
        self.onset_frames = 0;
        self.speech = None;
        self.voiced_ms = 0;
        self.silence_ms = 0;
        self.utterance_ms = 0;
        self.quiet_ms = 0;
    }

    pub fn push(&mut self, samples: &[f32]) -> Vec<VadEvent> {
        let mut events = Vec::new();
        for &sample in samples {
            self.frame.push(sample);
            if self.frame.len() == FRAME {
                let frame = std::mem::take(&mut self.frame);
                self.analyse(&frame, &mut events);
                self.frame = frame;
                self.frame.clear();
            }
        }
        events
    }

    fn threshold(&self, factor: f32) -> f32 {
        (self.noise * factor).max(MIN_LEVEL)
    }

    fn remember(&mut self, frame: &[f32]) {
        self.preroll.extend(frame.iter().copied());
        while self.preroll.len() > PREROLL {
            self.preroll.pop_front();
        }
    }

    fn analyse(&mut self, frame: &[f32], events: &mut Vec<VadEvent>) {
        let level = rms(frame);
        if self.calibrated < CALIBRATION_FRAMES {
            self.calibrated += 1;
            self.noise = if self.calibrated == 1 { level } else { self.noise + (level - self.noise) / self.calibrated as f32 };
            self.remember(frame);
            self.idle(events);
            return;
        }
        match self.speech.as_mut() {
            Some(speech) => {
                speech.extend_from_slice(frame);
                self.utterance_ms += FRAME_MS;
                if level > (self.noise * KEEP_FACTOR).max(MIN_LEVEL) {
                    self.voiced_ms += FRAME_MS;
                    self.silence_ms = 0;
                } else {
                    self.silence_ms += FRAME_MS;
                }
                if self.silence_ms >= self.config.end_silence_ms || self.utterance_ms >= MAX_UTTERANCE_MS {
                    let mut speech = self.speech.take().unwrap_or_default();
                    let silent = (self.silence_ms as usize * SAMPLE_RATE as usize / 1000).saturating_sub(TAIL);
                    speech.truncate(speech.len().saturating_sub(silent));
                    if self.voiced_ms >= MIN_SPEECH_MS {
                        events.push(VadEvent::Utterance(speech));
                    }
                    self.voiced_ms = 0;
                    self.silence_ms = 0;
                    self.utterance_ms = 0;
                    self.quiet_ms = 0;
                    self.preroll.clear();
                }
            }
            None => {
                if level > self.threshold(START_FACTOR) {
                    self.onset.extend_from_slice(frame);
                    self.onset_frames += 1;
                    // Un bruit qui monte et reste (ventilateur) finit par entrer dans le bruit de fond.
                    self.noise += (level - self.noise) * 0.002;
                    if self.onset_frames >= ONSET_FRAMES {
                        let mut speech: Vec<f32> = self.preroll.drain(..).collect();
                        speech.append(&mut self.onset);
                        self.speech = Some(speech);
                        self.voiced_ms = self.onset_frames * FRAME_MS;
                        self.utterance_ms = self.voiced_ms;
                        self.silence_ms = 0;
                        self.onset_frames = 0;
                        events.push(VadEvent::Started);
                    }
                } else {
                    if !self.onset.is_empty() {
                        let onset = std::mem::take(&mut self.onset);
                        self.remember(&onset);
                        self.onset_frames = 0;
                    }
                    self.noise += (level - self.noise) * 0.05;
                    self.remember(frame);
                    self.idle(events);
                }
            }
        }
    }

    fn idle(&mut self, events: &mut Vec<VadEvent>) {
        self.quiet_ms += FRAME_MS;
        if self.quiet_ms >= self.config.idle_ms {
            self.quiet_ms = 0;
            events.push(VadEvent::Idle);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const RATE: usize = SAMPLE_RATE as usize;

    /// Bruit de fond pseudo-aléatoire, reproductible.
    pub(crate) fn noise(ms: usize, amplitude: f32, seed: &mut u32) -> Vec<f32> {
        (0..ms * RATE / 1000)
            .map(|_| {
                *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                ((*seed >> 8) as f32 / (1 << 24) as f32 * 2.0 - 1.0) * amplitude
            })
            .collect()
    }

    /// Voix factice : un son de 180 Hz dont l’amplitude varie comme des syllabes, sur un bruit de fond.
    pub(crate) fn voice(ms: usize, seed: &mut u32) -> Vec<f32> {
        let background = noise(ms, 0.003, seed);
        background
            .iter()
            .enumerate()
            .map(|(at, base)| {
                let t = at as f32 / RATE as f32;
                let syllables = 0.6 + 0.4 * (t * 2.0 * std::f32::consts::PI * 4.0).sin().abs();
                base + 0.2 * syllables * (t * 2.0 * std::f32::consts::PI * 180.0).sin()
            })
            .collect()
    }

    fn config(end_silence_ms: u32) -> Endpointing {
        Endpointing { end_silence_ms, idle_ms: 30_000 }
    }

    /// Les événements d’un signal donné par morceaux de 50 ms, comme le relevé du micro.
    fn run(endpointer: &mut Endpointer, signal: &[f32]) -> Vec<VadEvent> {
        signal.chunks(RATE / 20).flat_map(|chunk| endpointer.push(chunk)).collect()
    }

    fn utterances(events: &[VadEvent]) -> Vec<usize> {
        events.iter().filter_map(|event| if let VadEvent::Utterance(audio) = event { Some(audio.len()) } else { None }).collect()
    }

    #[test]
    fn a_sentence_ends_after_the_chosen_silence_and_keeps_its_first_syllable() {
        let mut seed = 7;
        let mut signal = noise(500, 0.003, &mut seed);
        signal.extend(voice(1_200, &mut seed));
        let silence_start = signal.len();
        signal.extend(noise(1_500, 0.003, &mut seed));
        let mut endpointer = Endpointer::new(config(900));
        let mut events = Vec::new();
        let mut ended_at = None;
        for (index, chunk) in signal.chunks(RATE / 20).enumerate() {
            let found = endpointer.push(chunk);
            if ended_at.is_none() && found.iter().any(|event| matches!(event, VadEvent::Utterance(_))) {
                ended_at = Some((index + 1) * RATE / 20);
            }
            events.extend(found);
        }
        assert!(matches!(events.first(), Some(VadEvent::Started)));
        let lengths = utterances(&events);
        assert_eq!(lengths.len(), 1, "une seule phrase : {events:?}");
        // 1,2 s de voix, 300 ms d’avant, 200 ms d’après (à une trame près).
        let expected = 1_200 * RATE / 1000 + PREROLL + TAIL;
        assert!(lengths[0].abs_diff(expected) <= 2 * FRAME, "{} échantillons, {} attendus", lengths[0], expected);
        // La fin est vue 900 ms après la dernière syllabe, à un relevé (50 ms) près.
        let waited_ms = (ended_at.unwrap() - silence_start) * 1000 / RATE;
        assert!((900..=960).contains(&waited_ms), "fin vue après {waited_ms} ms de silence");
    }

    #[test]
    fn a_short_pause_inside_a_sentence_does_not_cut_it() {
        let mut seed = 11;
        let mut signal = noise(400, 0.003, &mut seed);
        signal.extend(voice(800, &mut seed));
        signal.extend(noise(500, 0.003, &mut seed));
        signal.extend(voice(700, &mut seed));
        signal.extend(noise(1_200, 0.003, &mut seed));
        let events = run(&mut Endpointer::new(config(800)), &signal);
        assert_eq!(utterances(&events).len(), 1, "la pause de 500 ms reste dans la phrase");

        let events = run(&mut Endpointer::new(config(400)), &signal);
        assert_eq!(utterances(&events).len(), 2, "réglé à 400 ms, la même pause coupe la phrase");
    }

    #[test]
    fn a_click_or_a_cough_is_not_a_sentence() {
        let mut seed = 3;
        let mut signal = noise(400, 0.003, &mut seed);
        signal.extend(voice(40, &mut seed));
        signal.extend(noise(600, 0.003, &mut seed));
        signal.extend(voice(140, &mut seed));
        signal.extend(noise(1_500, 0.003, &mut seed));
        let events = run(&mut Endpointer::new(config(800)), &signal);
        assert!(utterances(&events).is_empty(), "{events:?}");
    }

    #[test]
    fn nobody_speaking_ends_after_the_idle_delay() {
        let mut seed = 5;
        let signal = noise(5_100, 0.004, &mut seed);
        let mut endpointer = Endpointer::new(Endpointing { end_silence_ms: 800, idle_ms: 5_000 });
        let events = run(&mut endpointer, &signal);
        assert_eq!(events, vec![VadEvent::Idle]);

        // Une phrase remet le compte à zéro.
        let mut endpointer = Endpointer::new(Endpointing { end_silence_ms: 800, idle_ms: 5_000 });
        let mut signal = noise(3_000, 0.004, &mut seed);
        signal.extend(voice(600, &mut seed));
        signal.extend(noise(4_000, 0.004, &mut seed));
        let events = run(&mut endpointer, &signal);
        assert!(!events.contains(&VadEvent::Idle), "{events:?}");
    }

    #[test]
    fn a_noisy_room_raises_the_threshold() {
        let mut seed = 9;
        // Pièce bruyante (0,03) : le bruit seul ne fait pas de phrase ; une voix plus forte, si.
        let mut signal = noise(2_000, 0.03, &mut seed);
        let loud: Vec<f32> = voice(900, &mut seed).iter().map(|sample| sample * 2.5).collect();
        signal.extend(loud);
        signal.extend(noise(1_500, 0.03, &mut seed));
        let events = run(&mut Endpointer::new(config(800)), &signal);
        assert_eq!(utterances(&events).len(), 1, "{:?}", events.iter().map(|e| matches!(e, VadEvent::Started)).collect::<Vec<_>>());
    }

    #[test]
    fn reset_forgets_the_sentence_in_progress() {
        let mut seed = 13;
        let mut endpointer = Endpointer::new(config(800));
        let mut signal = noise(400, 0.003, &mut seed);
        signal.extend(voice(500, &mut seed));
        run(&mut endpointer, &signal);
        assert!(endpointer.in_speech());
        endpointer.reset();
        assert!(!endpointer.in_speech());
        let events = run(&mut endpointer, &noise(1_500, 0.003, &mut seed));
        assert!(utterances(&events).is_empty());
    }
}
