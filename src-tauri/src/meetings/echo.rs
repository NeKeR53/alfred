//! Casque ou haut-parleurs, sans réglage : l’écho de la visio est retiré de la piste du micro.
//!
//! Sur des haut-parleurs, la voix des autres participants revient dans le micro. L’annuleur d’écho de WebRTC (AEC3,
//! porté en Rust par `sonora`) connaît le son du système : il retrouve son retard, apprend la pièce et le retire du
//! micro, même quand l’utilisateur parle en même temps.
//!
//! **Au casque, rien ne se perd.** L’annuleur suppose un écho à ses débuts : il baissait la voix de l’utilisateur
//! pendant 10 s quand les deux côtés parlaient ensemble (mesuré). Il n’a donc la parole que sur une preuve
//! ([`Detector`]) : le micro contient une copie du son du système, toujours au même retard. Sinon, la piste est le
//! micro tel quel. Les trames attendent [`HOLD`], le temps que la preuve arrive : le premier mot de la visio sur les
//! haut-parleurs est déjà nettoyé.
//!
//! Un reste d’écho peut passer (haut-parleurs forts, pièce qui résonne). Là où l’annulation a retiré presque tout le
//! son du micro ([`ERASED`]), le micro n’était que l’écho : le reste devient un silence. Aucun de ces contrôles ne
//! compare le niveau des deux pistes : sous Windows, le son du système n’est jamais muet.

use std::collections::VecDeque;
use std::sync::Arc;

use rustfft::num_complex::Complex32;
use rustfft::{Fft, FftPlanner};
use sonora::config::EchoCanceller;
use sonora::{AudioProcessing, Config, StreamConfig};

use crate::voice::api::audio::SAMPLE_RATE;

/// Trame de l’annuleur : 10 ms.
const FRAME: usize = SAMPLE_RATE as usize / 100;
/// Avance donnée au son du système. Les deux flux ont chacun leur file : l’écho peut arriver avant le son du système
/// qui l’a produit, et l’annuleur ne remonte pas le temps.
const LEAD: usize = SAMPLE_RATE as usize / 5;
/// Fenêtre du contrôle du reste d’écho, centrée sur la trame : 41 trames.
const HALF: usize = 20;
/// Attente d’une trame, le temps de savoir si le micro contient l’écho : 1,4 s.
const HOLD: usize = 140;
/// Avec un écho fort dans une pièce qui résonne, la preuve vient en 5 s (mesuré) : on revoit les 10 s d’avant.
const UNSURE: u64 = SAMPLE_RATE as u64 * 10;
/// Part de l’énergie du micro qui reste quand il n’était que l’écho : −9 dB.
const ERASED: f32 = 0.126;
/// Énergie sous laquelle le son du système est muet.
const SILENT: f32 = 1e-10;

/// Retard des pistes rendues par [`Echo::push`] sur le son reçu.
#[cfg(test)]
const LAG: usize = LEAD + (HOLD + 1) * FRAME;

struct Frame {
    mic: Vec<f32>,
    clean: Vec<f32>,
    system: Vec<f32>,
    /// Énergie du micro avant et après l’annulation.
    before: f32,
    after: f32,
}

pub struct Echo {
    apm: AudioProcessing,
    detector: Detector,
    /// Le micro et le son du système reçus ; le micro garde [`LEAD`] d’avance à consommer.
    mic: VecDeque<f32>,
    system: VecDeque<f32>,
    /// Le son du système en attente du micro nettoyé.
    behind: VecDeque<f32>,
    frames: VecDeque<Frame>,
    /// Trames à ne pas rendre : l’avance du début.
    skip: usize,
    /// Trames avant celle à rendre dans `frames`.
    past: usize,
    /// Le son du système a déjà parlé. Avant, le micro passe tel quel.
    heard: bool,
    received: u64,
    given: u64,
    /// Son rendu juste avant que l’écho soit reconnu, en échantillons : la visio a pu y passer dans la piste du micro.
    pub unsure: Vec<(u64, u64)>,
    /// Trames rendues, celles nettoyées de l’écho, et celles tues (journal).
    pub total: u64,
    pub on_speakers: u64,
    pub muted: u64,
}

impl Default for Echo {
    fn default() -> Self {
        let stream = StreamConfig::new(SAMPLE_RATE, 1);
        let config = Config { echo_canceller: Some(EchoCanceller::default()), ..Default::default() };
        Self {
            apm: AudioProcessing::builder().config(config).capture_config(stream).render_config(stream).build(),
            detector: Detector::default(),
            mic: std::iter::repeat_n(0.0, LEAD).collect(),
            system: VecDeque::new(),
            behind: VecDeque::new(),
            frames: VecDeque::new(),
            skip: LEAD / FRAME,
            past: 0,
            heard: false,
            received: 0,
            given: 0,
            unsure: Vec::new(),
            total: 0,
            on_speakers: 0,
            muted: 0,
        }
    }
}

/// Fenêtre de la preuve (0,5 s) et son pas (0,125 s).
const WINDOW: usize = 8_192;
const HOP: usize = 2_000;
/// Retards cherchés, du micro sur le son du système : de −125 à +310 ms.
const EARLY: usize = 2_000;
const LATE: usize = 5_000;
/// Part gardée des fenêtres d’avant.
const MEMORY: f32 = 0.8;
/// Hauteur du pic de corrélation, en écarts moyens, qui compte.
const PEAK: f32 = 7.0;
/// Écart de retard toléré d’une fenêtre à la suivante : 2,5 ms.
const SAME_LAG: i32 = 40;
/// Fenêtres de suite avec un pic au même retard : la preuve de l’écho (1 s), et ce qui la renouvelle. Mesuré sur de
/// vraies voix : 6 de suite au plus en 3 h de voix différentes (une voyelle tenue ressemble un instant à une autre) ;
/// un écho en donne des dizaines.
const PROOF: u32 = 8;
const RENEWAL: u32 = 4;
/// Fenêtres où le son du système s’entend, sans preuve, après lesquelles l’écho a cessé (casque branché) : 10 s.
const FORGET: u32 = 80;

/// Le micro contient-il une copie du son du système ? Corrélation des phases (GCC-PHAT) des deux sons entre 200 et
/// 4 000 Hz : une copie donne un pic au même retard, fenêtre après fenêtre ; deux voix différentes n’en donnent pas.
struct Detector {
    fft: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
    shape: Vec<f32>,
    mic: Vec<f32>,
    system: Vec<f32>,
    cross: Vec<Complex32>,
    /// Retard du dernier pic, et fenêtres de suite à ce retard.
    lag: Option<i32>,
    run: u32,
    unproved: u32,
    echo: bool,
}

impl Default for Detector {
    fn default() -> Self {
        let mut planner = FftPlanner::new();
        Self {
            fft: planner.plan_fft_forward(WINDOW),
            inverse: planner.plan_fft_inverse(WINDOW),
            shape: (0..WINDOW).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / WINDOW as f32).cos()).collect(),
            mic: Vec::new(),
            system: Vec::new(),
            cross: vec![Complex32::default(); WINDOW],
            lag: None,
            run: 0,
            unproved: 0,
            echo: false,
        }
    }
}

impl Detector {
    fn push(&mut self, mic: &[f32], system: &[f32]) {
        self.mic.extend(mic);
        self.system.extend(system);
        while self.mic.len() >= WINDOW {
            // Son du système muet : rien à apprendre.
            if energy(&self.system[..WINDOW]) > 1e-8 {
                let (height, lag) = self.peak();
                let lag = (height > PEAK).then_some(lag);
                self.run = match (self.lag, lag) {
                    (Some(before), Some(now)) if (before - now).abs() <= SAME_LAG => self.run + 1,
                    (_, now) => u32::from(now.is_some()),
                };
                self.lag = lag;
                self.echo |= self.run >= PROOF;
                self.unproved = if self.run >= RENEWAL { 0 } else { self.unproved + 1 };
                self.echo &= self.unproved < FORGET;
            }
            self.mic.drain(..HOP);
            self.system.drain(..HOP);
        }
    }

    /// La hauteur et le retard du plus haut pic.
    fn peak(&mut self) -> (f32, i32) {
        let spectrum = |samples: &[f32]| {
            let mut out: Vec<Complex32> = samples.iter().zip(&self.shape).map(|(s, w)| Complex32::new(s * w, 0.0)).collect();
            self.fft.process(&mut out);
            out
        };
        let (mic, system) = (spectrum(&self.mic[..WINDOW]), spectrum(&self.system[..WINDOW]));
        let bin = |hertz: usize| hertz * WINDOW / SAMPLE_RATE as usize;
        for k in bin(200)..bin(4_000) {
            let cross = mic[k] * system[k].conj();
            self.cross[k] = self.cross[k] * MEMORY + cross / (cross.norm() + 1e-12) * (1.0 - MEMORY);
        }
        // La moitié positive du spectre suffit : la partie réelle est la corrélation.
        let mut correlation = self.cross.clone();
        self.inverse.process(&mut correlation);
        let lags = correlation[WINDOW - EARLY..].iter().chain(&correlation[..LATE]).map(|c| c.re);
        let (mut highest, mut at, mut power) = (0f32, 0, 0f32);
        for (i, value) in lags.enumerate() {
            power += value * value;
            if value.abs() > highest {
                (highest, at) = (value.abs(), i as i32);
            }
        }
        (highest / (power / (EARLY + LATE) as f32).sqrt().max(1e-12), at)
    }
}

fn energy(samples: &[f32]) -> f32 {
    samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32
}

impl Echo {
    /// Reçoit autant de micro que de son du système ; ajoute à `mic_out` et `system_out` les pistes prêtes, de même
    /// longueur, en retard de [`LAG`] au plus.
    pub fn push(&mut self, mic: &[f32], system: &[f32], mic_out: &mut Vec<f32>, system_out: &mut Vec<f32>) {
        self.received += mic.len() as u64;
        let known = self.detector.echo;
        self.feed(mic, system);
        if self.detector.echo && !known && self.given > 0 {
            self.unsure.push((self.given.saturating_sub(UNSURE), self.given));
        }
        while self.frames.len() > self.past + HOLD {
            self.give(mic_out, system_out);
        }
    }

    /// Rend sans attendre ce qui est déjà nettoyé : quelqu’un attend la transcription des derniers mots.
    pub fn hurry(&mut self, mic_out: &mut Vec<f32>, system_out: &mut Vec<f32>) {
        while self.frames.len() > self.past {
            self.give(mic_out, system_out);
        }
    }

    /// La fin : les pistes rendues ont en tout la longueur du son reçu.
    pub fn finish(&mut self, mic_out: &mut Vec<f32>, system_out: &mut Vec<f32>) {
        let silence = vec![0.0; LEAD + FRAME];
        self.feed(&silence, &silence);
        while self.frames.len() > self.past && self.given < self.received {
            self.give(mic_out, system_out);
        }
        let excess = (self.given.saturating_sub(self.received)) as usize;
        mic_out.truncate(mic_out.len() - excess.min(mic_out.len()));
        system_out.truncate(system_out.len() - excess.min(system_out.len()));
        self.given = self.received;
    }

    fn feed(&mut self, mic: &[f32], system: &[f32]) {
        // Un pilote peut rendre un échantillon qui n’est pas un nombre : l’annuleur en garderait la trace partout.
        let sound = |samples: &[f32]| -> Vec<f32> { samples.iter().map(|s| if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 }).collect() };
        let system = sound(system);
        let mic = sound(mic);
        self.detector.push(&mic, &system);
        self.mic.extend(&mic);
        self.system.extend(&system);
        self.behind.extend(&system);
        while self.system.len() >= FRAME {
            let mic: Vec<f32> = self.mic.drain(..FRAME).collect();
            let system: Vec<f32> = self.system.drain(..FRAME).collect();
            self.heard |= energy(&system) > SILENT;
            let clean = if self.heard { self.cancel(&mic, &system) } else { mic.clone() };
            if self.skip > 0 {
                self.skip -= 1;
                continue;
            }
            let behind: Vec<f32> = self.behind.drain(..FRAME).collect();
            self.frames.push_back(Frame { before: energy(&mic), after: energy(&clean), mic, clean, system: behind });
        }
    }

    /// Une trame du micro sans l’écho. Une trame que l’annuleur refuse reste entière : mieux vaut un écho qu’un trou.
    fn cancel(&mut self, mic: &[f32], system: &[f32]) -> Vec<f32> {
        let (mut unused, mut clean) = (vec![0.0; FRAME], vec![0.0; FRAME]);
        let done = self.apm.process_render_f32(&[system], &mut [&mut unused]).and_then(|()| {
            let _ = self.apm.set_stream_delay_ms(0);
            self.apm.process_capture_f32(&[mic], &mut [&mut clean])
        });
        if done.is_ok() { clean } else { mic.to_vec() }
    }

    /// Rend la trame suivante : le micro tel quel sans preuve d’écho ; sinon nettoyée, et tue si l’annulation a presque
    /// tout retiré autour d’elle.
    fn give(&mut self, mic_out: &mut Vec<f32>, system_out: &mut Vec<f32>) {
        let (before, after) = self.frames.iter().take(self.past + HALF + 1).fold((0.0, 0.0), |(b, a), f| (b + f.before, a + f.after));
        let frame = &self.frames[self.past];
        if !self.detector.echo {
            mic_out.extend(&frame.mic);
        } else if before > SILENT && after < before * ERASED {
            self.muted += 1;
            mic_out.extend(std::iter::repeat_n(0.0, FRAME));
        } else {
            mic_out.extend(&frame.clean);
        }
        system_out.extend(&frame.system);
        self.total += 1;
        self.on_speakers += u64::from(self.detector.echo);
        self.given += FRAME as u64;
        if self.past == HALF {
            self.frames.pop_front();
        } else {
            self.past += 1;
        }
    }
}

/// Un passage du micro répète-t-il ce que dit la visio au même moment ? Sept mots sur dix au moins s’y retrouvent, sur
/// trois mots ou plus : une réponse courte (« oui, d’accord ») reste toujours.
pub fn repeats(text: &str, call: &str) -> bool {
    let words = |text: &str| -> Vec<String> { text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect() };
    let (said, mut heard) = (words(text), words(call));
    let found = said.iter().filter(|word| heard.iter().position(|other| other == *word).map(|at| heard.swap_remove(at)).is_some()).count();
    said.len() >= 3 && found * 10 >= said.len() * 7
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Une voix d’essai : des impulsions à la hauteur de la voix (`pitch`, en hertz), qui change à chaque syllabe, et un
    /// peu de souffle. Un simple bruit ne convient pas : l’annuleur ne le prend pas pour quelqu’un qui parle.
    fn voice(seconds: f32, mut seed: u32, pitch: f32) -> Vec<f32> {
        let mut random = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as f32 / u32::MAX as f32
        };
        let mut out = Vec::new();
        while out.len() < (seconds * 16_000.0) as usize {
            let (length, period, tint) = (1_800 + (random() * 3_000.0) as usize, (16_000.0 / (pitch * (0.8 + 0.5 * random()))) as usize, 0.75 + 0.2 * random());
            let mut last = 0.0;
            for i in 0..length {
                last = tint * last + if i % period == 0 { 0.5 } else { 0.02 * (random() - 0.5) };
                out.push(last * 0.6);
            }
            out.extend(std::iter::repeat_n(0.0, 400 + (random() * 2_000.0) as usize));
        }
        out.truncate((seconds * 16_000.0) as usize);
        out
    }

    /// L’écho d’un haut-parleur : 60 ms de retard, un rebond, moins fort.
    fn through_the_room(sound: &[f32]) -> Vec<f32> {
        (0..sound.len()).map(|i| 0.5 * i.checked_sub(960).map_or(0.0, |j| sound[j]) + 0.2 * i.checked_sub(1_700).map_or(0.0, |j| sound[j])).collect()
    }

    fn clean(mic: &[f32], system: &[f32]) -> Vec<f32> {
        let (mut echo, mut out, mut far, mut given) = (Echo::default(), Vec::new(), Vec::new(), 0);
        for (mic, system) in mic.chunks(1_537).zip(system.chunks(1_537)) {
            echo.push(mic, system, &mut out, &mut far);
            given += mic.len();
            assert!(given <= out.len() + LAG, "retard au-delà de LAG");
            assert_eq!(out.len(), far.len());
        }
        echo.finish(&mut out, &mut far);
        assert_eq!(out.len(), mic.len(), "la piste garde sa longueur");
        assert_eq!(far, system, "le son du système ne change pas et reste à l’instant du micro");
        out
    }

    /// Haut-parleurs : la visio disparaît du micro, et la réponse de l’utilisateur reste entière.
    #[test]
    fn on_speakers_the_far_voice_leaves_the_microphone_and_the_answer_stays() {
        let from = 12 * 16_000;
        let mut system = voice(16.0, 7, 120.0);
        system[from - 8_000..].fill(0.0);
        let mut mic = through_the_room(&system);
        let near = voice(4.0, 99, 210.0);
        mic[from..].iter_mut().zip(&near).for_each(|(slot, sample)| *slot += sample);
        let out = clean(&mic, &system);
        let (echo_before, echo_after) = (energy(&mic[..from - 8_000]), energy(&out[..from - 8_000]));
        assert!(echo_after < echo_before / 100.0, "écho : {echo_before} puis {echo_after}");
        let (said, kept) = (energy(&near), energy(&out[from..]));
        // 1,5 dB : un écart qui ne s’entend pas.
        assert!(kept > said * 0.7 && kept < said * 1.4, "réponse de l’utilisateur : {said} puis {kept}");
    }

    /// Casque : la piste est le micro, à l’échantillon près, même quand les deux parlent ensemble dès la première seconde.
    #[test]
    fn with_a_headset_the_microphone_is_left_alone() {
        let mic = voice(10.0, 99, 210.0);
        assert_eq!(clean(&mic, &voice(10.0, 7, 120.0)), mic);
        assert_eq!(clean(&mic, &vec![0.0; mic.len()]), mic, "sans son du système");
    }

    /// Le casque se débranche en réunion : les haut-parleurs sont reconnus avant que leur premier mot ne soit écrit.
    #[test]
    fn unplugging_the_headset_is_noticed_before_the_first_word_is_written() {
        let system = voice(16.0, 7, 120.0);
        let mut mic = vec![0.0; system.len()];
        let from = 8 * 16_000;
        mic[from..].copy_from_slice(&through_the_room(&system)[from..]);
        let out = clean(&mic, &system);
        let left = energy(&out[from + 16_000..]) / energy(&mic[from + 16_000..]);
        assert!(left < 0.01, "reste d’écho : {left}");
    }

    #[test]
    fn only_a_passage_with_the_words_of_the_call_is_a_repeat() {
        let call = "Bonjour à tous, on commence par le budget de janvier.";
        assert!(repeats("Bonjour à tous, on commence par le budjet de janvier", call));
        assert!(!repeats("Oui, bonjour. Je partage mon écran sur le budget.", call));
        assert!(!repeats("Bonjour à", call), "trop court pour juger");
    }

    /// Une coupe demandée n’attend pas la preuve : seule l’avance du son du système reste due.
    #[test]
    fn a_hurried_track_is_only_the_lead_behind() {
        let (mic, system) = (voice(3.0, 5, 210.0), voice(3.0, 6, 120.0));
        let (mut echo, mut out, mut far) = (Echo::default(), Vec::new(), Vec::new());
        echo.push(&mic, &system, &mut out, &mut far);
        echo.hurry(&mut out, &mut far);
        assert!(mic.len() - out.len() <= LEAD + FRAME, "{}", mic.len() - out.len());
        echo.push(&mic, &system, &mut out, &mut far);
        echo.finish(&mut out, &mut far);
        assert_eq!((out.len(), far.len()), (2 * mic.len(), 2 * mic.len()));
    }

    /// Un son abîmé (NaN, infini, saturé) ne ferme pas Alfred et ne salit pas la suite.
    #[test]
    fn a_broken_sound_passes_without_harm() {
        let mut mic = voice(3.0, 5, 210.0);
        let mut system = voice(3.0, 6, 120.0);
        for i in (0..16_000).step_by(97) {
            mic[i] = [f32::NAN, f32::INFINITY, -1e30][i % 3];
            system[i + 50] = [f32::NEG_INFINITY, 1e30, f32::NAN][i % 3];
        }
        let (mut echo, mut out, mut far) = (Echo::default(), Vec::new(), Vec::new());
        echo.push(&mic, &system, &mut out, &mut far);
        echo.finish(&mut out, &mut far);
        assert!(out.iter().chain(&far).all(|s| s.is_finite() && s.abs() <= 1.5));
        assert!(energy(&out[32_000..]) > 0.1 * energy(&mic[32_000..]));
    }
}
