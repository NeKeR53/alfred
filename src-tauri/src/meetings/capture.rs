//! Capture d’une réunion : le micro, et le son du système (ce que disent les autres participants d’une visio).
//!
//! **Son du système** : cpal 0.18 l’enregistre quand on ouvre un flux d’entrée sur le périphérique de sortie.
//! - macOS : une « prise » Core Audio (`AudioHardwareCreateProcessTap`) branchée sur un agrégat privé, macOS 14.2 au
//!   moins (cpal annonce 14.6 pour un fonctionnement sûr). macOS demande l’accord de l’utilisateur (« Enregistrement
//!   de l’audio du système », clé `NSAudioCaptureUsageDescription` de l’Info.plist). Refusé, la création de la prise
//!   échoue ou ne rend que du silence : la réunion s’enregistre alors au micro seul, et la page le dit.
//! - Windows : WASAPI en mode « loopback » sur la sortie par défaut, sans accord à demander.
//!
//! Les deux flux ont chacun leur horloge : le micro donne la cadence, le son du système est pris à la même longueur
//! (complété de silence s’il manque, son retard au-delà d’une seconde est abandonné). Le mélange part dans le WAV de
//! la réunion ; les deux pistes séparées dans un second WAV (gauche : micro, droite : système).

use std::collections::VecDeque;
use std::sync::mpsc as std_mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};

use crate::voice::audio::{downmix, Resampler, SAMPLE_RATE};

/// Sans permission, Core Audio peut bloquer l’ouverture d’un flux : on n’attend pas plus.
const START_TIMEOUT: Duration = Duration::from_secs(8);
/// Entre deux essais de réouverture d’un micro perdu.
const RETRY_EVERY: Duration = Duration::from_secs(5);
/// Retard toléré du son du système sur le micro.
const MAX_SYSTEM_BACKLOG: usize = SAMPLE_RATE as usize;

/// File d’échantillons 16 kHz mono remplie par le thread audio d’un flux.
pub type Queue = Arc<Mutex<VecDeque<f32>>>;

/// Ce qui s’ouvre : le micro enregistre déjà, le son du système suit.
pub struct Opened {
    pub mic: Queue,
    /// Réponse de l’ouverture du son du système : sa file, ou pourquoi il n’est pas enregistré. Lue par
    /// [`Opened::system_ready`] ; prise une fois rendue.
    system: Option<std_mpsc::Receiver<Result<Queue, String>>>,
    opened_at: Instant,
    /// Erreurs des flux pendant l’enregistrement.
    pub errors: Arc<Mutex<Vec<String>>>,
    /// Le micro ouvert : de quoi le fermer, et son fil. Remplacés par une réouverture.
    mic_stream: Option<(std_mpsc::Sender<()>, std::thread::JoinHandle<()>)>,
    /// Réouverture en cours du micro, et le début du dernier essai.
    reopening: Option<Opening>,
    tried_at: Option<Instant>,
    /// Le micro que rend la réouverture d’un essai.
    #[cfg(test)]
    pub next_mic: Option<Queue>,
    /// Lâchés, ils ferment les flux.
    stops: Vec<std_mpsc::Sender<()>>,
    /// Fils à attendre à la fermeture. Un son du système qui ne répond pas n’y est pas : il se ferme seul.
    threads: Vec<std::thread::JoinHandle<()>>,
    system_thread: Option<std::thread::JoinHandle<()>>,
}

impl Opened {
    /// Le son du système, une seule fois : sa file, ou la raison de son absence. `None` : il s’ouvre encore, ou il a
    /// déjà été rendu.
    pub fn system_ready(&mut self) -> Option<Result<Queue, String>> {
        let answer = match self.system.as_ref()?.try_recv() {
            Ok(answer) => {
                self.threads.extend(self.system_thread.take());
                answer
            }
            Err(std_mpsc::TryRecvError::Disconnected) => Err(crate::i18n::fr("l’ouverture s’est interrompue").to_string()),
            Err(std_mpsc::TryRecvError::Empty) if self.opened_at.elapsed() < START_TIMEOUT => return None,
            Err(std_mpsc::TryRecvError::Empty) => Err(crate::i18n::fr(format!("il ne répond pas après {} s", START_TIMEOUT.as_secs()))),
        };
        // Ouvert trop tard, son fil ne trouve plus personne et referme le flux.
        self.system = None;
        Some(answer)
    }

    /// Le micro ne donne plus rien (casque débranché, micro par défaut changé) : rouvre le micro par défaut, sans
    /// attendre. Appelée à chaque passage, elle essaie toutes les [`RETRY_EVERY`] et rend `true` quand il revient.
    pub fn reopen_mic(&mut self) -> bool {
        // Un test n’ouvre jamais le vrai micro du poste.
        #[cfg(test)]
        if self.mic_stream.is_none() {
            return self.next_mic.take().map(|queue| self.mic = queue).is_some();
        }
        if let Some((answer, stop, thread)) = self.reopening.take() {
            match answer.try_recv() {
                Ok(Ok(queue)) => {
                    self.mic = queue;
                    // L’ancien flux se ferme avec son émetteur ; son fil, peut-être bloqué, n’est pas attendu.
                    self.mic_stream = Some((stop, thread));
                    return true;
                }
                Err(std_mpsc::TryRecvError::Empty) if self.tried_at.is_some_and(|at| at.elapsed() < START_TIMEOUT) => {
                    self.reopening = Some((answer, stop, thread));
                    return false;
                }
                Ok(Err(_)) | Err(_) => {}
            }
        }
        if self.tried_at.is_none_or(|at| at.elapsed() >= RETRY_EVERY) {
            self.tried_at = Some(Instant::now());
            let errors = self.errors.clone();
            self.reopening = open_on_thread("alfred-meeting-mic", move |queue| open_mic(queue, errors)).ok();
        }
        false
    }

    pub fn stop(self) {
        if let Some((stop, thread)) = self.mic_stream {
            drop(stop);
            let _ = thread.join();
        }
        drop(self.stops);
        for thread in self.threads {
            let _ = thread.join();
        }
    }

    /// Des flux de test : aucun appareil ne s’ouvre.
    #[cfg(test)]
    pub fn fake(mic: Queue, system: std_mpsc::Receiver<Result<Queue, String>>) -> Self {
        Self { mic, system: Some(system), opened_at: Instant::now(), errors: Arc::default(), mic_stream: None, reopening: None, tried_at: None, next_mic: None, stops: Vec::new(), threads: Vec::new(), system_thread: None }
    }
}

/// Réponse d’un fil d’ouverture, et de quoi fermer son flux.
type Opening = (std_mpsc::Receiver<Result<Queue, String>>, std_mpsc::Sender<()>, std::thread::JoinHandle<()>);

/// Ouvre un flux sur son propre fil, qui le garde jusqu’à la fermeture.
fn open_on_thread(name: &str, open: impl FnOnce(Queue) -> Result<cpal::Stream, String> + Send + 'static) -> Result<Opening, String> {
    let (ready, answer) = std_mpsc::channel();
    let (stop, stopped) = std_mpsc::channel::<()>();
    let thread = std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let queue = Queue::default();
            match open(queue.clone()) {
                Ok(stream) => {
                    if ready.send(Ok(queue)).is_ok() {
                        let _ = stopped.recv();
                    }
                    drop(stream);
                }
                Err(error) => {
                    let _ = ready.send(Err(error));
                }
            }
        })
        .map_err(|error| error.to_string())?;
    Ok((answer, stop, thread))
}

/// Le micro par défaut du moment.
fn open_mic(queue: Queue, errors: Arc<Mutex<Vec<String>>>) -> Result<cpal::Stream, String> {
    let device = cpal::default_host().default_input_device().ok_or_else(|| crate::i18n::fr("aucun micro").to_string())?;
    let config = device.default_input_config().map_err(|error| error.to_string())?;
    open_stream(&device, config, queue, errors, "micro")
}

/// Ouvre le micro, puis, si `system`, le son du système. Le micro est indispensable : l’enregistrement commence dès
/// qu’il répond. Le son du système non : il s’ouvre pendant ce temps, et sa lenteur ne retarde ni n’accuse le micro.
pub fn open(system: bool) -> Result<Opened, String> {
    let errors: Arc<Mutex<Vec<String>>> = Arc::default();
    let stream_errors = errors.clone();
    let (answer, mic_stop, mic_thread) = open_on_thread("alfred-meeting-mic", move |queue| open_mic(queue, stream_errors))?;
    let mic = match answer.recv_timeout(START_TIMEOUT) {
        Ok(Ok(mic)) => mic,
        Ok(Err(error)) => return Err(crate::i18n::fr(format!("le micro ne s’ouvre pas : {error}"))),
        Err(_) => return Err(crate::i18n::fr(format!("le micro ne répond pas après {} s", START_TIMEOUT.as_secs()))),
    };
    let mut opened = Opened {
        mic,
        system: None,
        opened_at: Instant::now(),
        errors: errors.clone(),
        mic_stream: Some((mic_stop, mic_thread)),
        reopening: None,
        tried_at: None,
        #[cfg(test)]
        next_mic: None,
        stops: Vec::new(),
        threads: Vec::new(),
        system_thread: None,
    };
    let opening = if system {
        open_on_thread("alfred-meeting-system", move |queue| {
            let device = cpal::default_host().default_output_device().ok_or_else(|| crate::i18n::fr("aucune sortie son").to_string())?;
            let config = device.default_output_config().map_err(|error| error.to_string())?;
            open_stream(&device, config, queue, errors, "son du système")
        })
    } else {
        Err(crate::i18n::fr("désactivé dans les réglages des réunions").to_string())
    };
    match opening {
        Ok((answer, stop, thread)) => {
            opened.system = Some(answer);
            opened.stops.push(stop);
            opened.system_thread = Some(thread);
        }
        Err(reason) => {
            let (ready, answer) = std_mpsc::channel();
            let _ = ready.send(Err(reason));
            opened.system = Some(answer);
        }
    }
    Ok(opened)
}

/// Ce que l’utilisateur peut faire quand le micro ne s’ouvre pas.
pub fn mic_help() -> &'static str {
    if cfg!(windows) {
        crate::i18n::fr("Vérifiez qu’un micro est branché et choisi par défaut (Paramètres Windows → Système → Son), et que les applications de bureau y ont accès (Paramètres Windows → Confidentialité et sécurité → Microphone).")
    } else {
        crate::i18n::fr("Vérifiez qu’un micro est branché et choisi comme entrée (Réglages du système → Son), et qu’Alfred y a accès (Réglages du système → Confidentialité et sécurité → Micro).")
    }
}

/// Ce que l’utilisateur peut faire quand le son du système manque.
pub fn system_help() -> &'static str {
    if cfg!(windows) {
        crate::i18n::fr("Vérifiez la sortie choisie dans Paramètres Windows → Système → Son.")
    } else {
        crate::i18n::fr("Autorisez Alfred dans Réglages du système → Confidentialité et sécurité → Enregistrement de l’écran et de l’audio du système.")
    }
}

fn open_stream(
    device: &cpal::Device,
    supported: cpal::SupportedStreamConfig,
    queue: Queue,
    errors: Arc<Mutex<Vec<String>>>,
    what: &'static str,
) -> Result<cpal::Stream, String> {
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let stream = match format {
        SampleFormat::F32 => build::<f32>(device, &config, queue, errors, what),
        SampleFormat::I16 => build::<i16>(device, &config, queue, errors, what),
        SampleFormat::I32 => build::<i32>(device, &config, queue, errors, what),
        SampleFormat::U16 => build::<u16>(device, &config, queue, errors, what),
        other => return Err(crate::i18n::fr(format!("format d’échantillon non géré : {other}"))),
    }
    .map_err(|error| error.to_string())?;
    stream.play().map_err(|error| error.to_string())?;
    Ok(stream)
}

fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    queue: Queue,
    errors: Arc<Mutex<Vec<String>>>,
    what: &'static str,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels);
    let mut resampler = Resampler::new(config.sample_rate);
    let (mut converted, mut mono, mut resampled) = (Vec::new(), Vec::new(), Vec::new());
    device.build_input_stream(
        *config,
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            converted.clear();
            converted.extend(data.iter().map(|&sample| sample.to_sample::<f32>()));
            mono.clear();
            downmix(&converted, channels, &mut mono);
            resampled.clear();
            resampler.process(&mono, &mut resampled);
            if let Ok(mut queue) = queue.lock() {
                queue.extend(resampled.iter().copied());
            }
        },
        move |error| {
            if let Ok(mut errors) = errors.lock() {
                if errors.len() < 20 {
                    errors.push(format!("{what} : {error}"));
                }
            }
        },
        None,
    )
}

/// Prend ce que le micro a produit et autant de son du système. Rend (micro, système).
pub fn drain(mic: &Queue, system: Option<&Queue>) -> (Vec<f32>, Vec<f32>) {
    let mic: Vec<f32> = mic.lock().map(|mut queue| queue.drain(..).collect()).unwrap_or_default();
    let mut other = vec![0.0; mic.len()];
    if let Some(system) = system {
        if let Ok(mut queue) = system.lock() {
            let excess = queue.len().saturating_sub(mic.len() + MAX_SYSTEM_BACKLOG);
            queue.drain(..excess);
            let take = queue.len().min(mic.len());
            for (slot, sample) in other.iter_mut().zip(queue.drain(..take)) {
                *slot = sample;
            }
        }
    }
    (mic, other)
}

/// Micro perdu : le son du système donne la cadence, le micro est un silence. Rend (micro, système).
pub fn drain_without_mic(system: Option<&Queue>) -> (Vec<f32>, Vec<f32>) {
    let other: Vec<f32> = system.and_then(|system| system.lock().ok().map(|mut queue| queue.drain(..).collect())).unwrap_or_default();
    (vec![0.0; other.len()], other)
}

/// Le mélange des deux pistes.
pub fn mix(mic: &[f32], system: &[f32]) -> Vec<f32> {
    mic.iter().zip(system).map(|(a, b)| (a + b).clamp(-1.0, 1.0)).collect()
}

/// La porte d’écho est désactivée : sous Windows, le son du système (loopback) n’est presque jamais muet (souffle,
/// bruit de confort de la visio, autres applications), il dépassait `ECHO_LEVEL` en continu, et la porte remplaçait
/// alors la voix du micro par ce bruit : la séparation ne trouvait plus aucune voix. À reprendre : plancher de bruit
/// de chaque piste, et écho reconnu par la corrélation du micro avec le son du système, pas par le seul niveau.
/// Désactivée, `voices.wav` n’est ni écrit ni refait, et la séparation lit le son complet (`audio.wav`).
pub const ECHO_GATE: bool = false;
/// Niveau (RMS) au-dessus duquel le son du système est actif : quelqu’un parle dans la visio.
pub const ECHO_LEVEL: f32 = 0.005;
/// Sans casque, la voix de la visio sort des haut-parleurs et revient dans le micro, en retard et colorée : le mélange
/// contient alors chaque voix distante deux fois, et la séparation en fait autant de voix de plus. Quand le son du
/// système est actif et que le micro n’est pas au moins `ECHO_RATIO` fois plus fort, le micro n’est que cet écho : le
/// son des voix ne garde que le son du système. Plus fort, c’est l’utilisateur qui parle par-dessus : on garde tout.
pub const ECHO_RATIO: f32 = 2.0;
/// Blocs de la porte d’écho : 10 ms à 16 kHz.
pub const ECHO_BLOCK: usize = 160;

/// Le son des voix pour la séparation (`voices.wav`), bloc de 10 ms par bloc : le son du système seul là où le micro
/// n’est que son écho, le mélange ailleurs. Rend le nombre de blocs et celui des blocs où l’écho a été retiré.
pub fn echo_gate(mic: &[f32], system: &[f32], mixed: &[f32], out: &mut Vec<f32>) -> (u64, u64) {
    let (mut blocks, mut gated) = (0, 0);
    for ((mic, system), mixed) in mic.chunks(ECHO_BLOCK).zip(system.chunks(ECHO_BLOCK)).zip(mixed.chunks(ECHO_BLOCK)) {
        blocks += 1;
        let level = rms(system);
        if level > ECHO_LEVEL && rms(mic) < ECHO_RATIO * level {
            gated += 1;
            out.extend_from_slice(system);
        } else {
            out.extend_from_slice(mixed);
        }
    }
    (blocks, gated)
}

/// La porte d’écho au fil de l’eau : les blocs de 10 ms sont comptés depuis le début du son, quelle que soit la
/// taille des morceaux reçus (le reste attend le morceau suivant). Pendant l’enregistrement comme en refaisant
/// `voices.wav` depuis `tracks.wav`, les mêmes blocs prennent donc les mêmes décisions.
#[derive(Default)]
pub struct EchoGate {
    mic: Vec<f32>,
    system: Vec<f32>,
    mixed: Vec<f32>,
    pub blocks: u64,
    pub gated: u64,
}

impl EchoGate {
    /// Ajoute un morceau ; écrit dans `out` le son des blocs complets.
    pub fn push(&mut self, mic: &[f32], system: &[f32], mixed: &[f32], out: &mut Vec<f32>) {
        self.mic.extend_from_slice(mic);
        self.system.extend_from_slice(system);
        self.mixed.extend_from_slice(mixed);
        let ready = self.mixed.len() / ECHO_BLOCK * ECHO_BLOCK;
        self.drain(ready, out);
    }

    /// Fin du son : le dernier bloc, incomplet.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        self.drain(self.mixed.len(), out);
    }

    fn drain(&mut self, count: usize, out: &mut Vec<f32>) {
        if count == 0 {
            return;
        }
        let (blocks, gated) = echo_gate(&self.mic[..count], &self.system[..count], &self.mixed[..count], out);
        self.blocks += blocks;
        self.gated += gated;
        self.mic.drain(..count);
        self.system.drain(..count);
        self.mixed.drain(..count);
    }
}

pub fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(amplitude: f32, step: f32) -> Vec<f32> {
        (0..ECHO_BLOCK * 3).map(|i| amplitude * (i as f32 * step).sin()).collect()
    }

    #[test]
    fn the_echo_gate_keeps_the_system_alone_when_the_microphone_only_hears_the_speakers() {
        let remote = wave(0.2, 0.05);
        // L’écho : la voix distante, plus faible et décalée, dans le micro.
        let echo: Vec<f32> = remote.iter().map(|s| s * 0.4).rev().collect();
        let mut out = Vec::new();
        assert_eq!(echo_gate(&echo, &remote, &mix(&echo, &remote), &mut out), (3, 3));
        assert_eq!(out, remote);
        // L’utilisateur seul : le micro tel quel.
        let local = wave(0.3, 0.03);
        let silent = vec![0.0; local.len()];
        out.clear();
        assert_eq!(echo_gate(&local, &silent, &mix(&local, &silent), &mut out), (3, 0));
        assert_eq!(out, local);
        // Les deux forts (l’utilisateur parle par-dessus la visio) : le mélange.
        let loud = wave(0.6, 0.03);
        let mixed = mix(&loud, &remote);
        out.clear();
        assert_eq!(echo_gate(&loud, &remote, &mixed, &mut out), (3, 0));
        assert_eq!(out, mixed);
    }

    #[test]
    fn the_microphone_sets_the_pace_and_system_backlog_is_bounded() {
        let mic = Queue::default();
        let system = Queue::default();
        mic.lock().unwrap().extend([0.1f32; 1_600]);
        system.lock().unwrap().extend([0.2f32; 800]);
        let (a, b) = drain(&mic, Some(&system));
        assert_eq!((a.len(), b.len()), (1_600, 1_600));
        assert_eq!(b[799], 0.2);
        assert_eq!(b[800], 0.0);
        // Le système a pris trois secondes d’avance : seule une seconde de retard est gardée.
        mic.lock().unwrap().extend([0.1f32; 1_600]);
        system.lock().unwrap().extend([0.2f32; 48_000]);
        let (a, b) = drain(&mic, Some(&system));
        assert_eq!((a.len(), b.len()), (1_600, 1_600));
        assert_eq!(system.lock().unwrap().len(), MAX_SYSTEM_BACKLOG);
        let mixed = mix(&a, &b);
        assert!((mixed[0] - 0.3).abs() < 1e-6);
    }
}
