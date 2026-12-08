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
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};

use crate::voice::audio::{downmix, Resampler, SAMPLE_RATE};

/// Sans permission, Core Audio peut bloquer l’ouverture d’un flux : on n’attend pas plus.
const START_TIMEOUT: Duration = Duration::from_secs(8);
/// Retard toléré du son du système sur le micro.
const MAX_SYSTEM_BACKLOG: usize = SAMPLE_RATE as usize;

/// File d’échantillons 16 kHz mono remplie par le thread audio d’un flux.
pub type Queue = Arc<Mutex<VecDeque<f32>>>;

/// Ce qui a pu s’ouvrir.
pub struct Opened {
    pub mic: Queue,
    /// `Err` : pourquoi le son du système n’est pas enregistré.
    pub system: Result<Queue, String>,
    /// Erreurs des flux pendant l’enregistrement.
    pub errors: Arc<Mutex<Vec<String>>>,
    stop: std_mpsc::Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Opened {
    pub fn stop(mut self) {
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Ouvre le micro et, si `system`, le son du système. Le micro est indispensable ; le son du système non.
pub fn open(system: bool) -> Result<Opened, String> {
    let (ready_tx, ready_rx) = std_mpsc::sync_channel(1);
    let (stop_tx, stop_rx) = std_mpsc::channel::<()>();
    let errors: Arc<Mutex<Vec<String>>> = Arc::default();
    let stream_errors = errors.clone();
    let thread = std::thread::Builder::new()
        .name("alfred-meeting-capture".into())
        .spawn(move || {
            let host = cpal::default_host();
            let mic_queue = Queue::default();
            let mic = host
                .default_input_device()
                .ok_or_else(|| "aucun micro".to_string())
                .and_then(|device| {
                    let config = device.default_input_config().map_err(|error| error.to_string())?;
                    open_stream(&device, config, mic_queue.clone(), stream_errors.clone(), "micro")
                });
            let mic = match mic {
                Ok(stream) => stream,
                Err(error) => {
                    let _ = ready_tx.send(Err(format!("le micro ne s’ouvre pas : {error}")));
                    return;
                }
            };
            let system_queue = Queue::default();
            let system_stream = if system {
                host.default_output_device()
                    .ok_or_else(|| "aucune sortie son".to_string())
                    .and_then(|device| {
                        let config = device.default_output_config().map_err(|error| error.to_string())?;
                        open_stream(&device, config, system_queue.clone(), stream_errors.clone(), "son du système")
                    })
                    .map(Some)
            } else {
                Err("désactivé dans les réglages des réunions".to_string())
            };
            let (system_stream, system_result) = match system_stream {
                Ok(stream) => (stream, Ok(system_queue)),
                Err(error) => (None, Err(error)),
            };
            let _ = ready_tx.send(Ok((mic_queue, system_result)));
            let _ = stop_rx.recv();
            drop(mic);
            drop(system_stream);
        })
        .map_err(|error| error.to_string())?;
    match ready_rx.recv_timeout(START_TIMEOUT) {
        Ok(Ok((mic, system))) => Ok(Opened { mic, system, errors, stop: stop_tx, thread: Some(thread) }),
        Ok(Err(error)) => Err(error),
        Err(_) => Err(format!(
            "le micro ne répond pas après {} s : vérifiez l’accès au micro d’Alfred dans les réglages du système",
            START_TIMEOUT.as_secs()
        )),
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
        other => return Err(format!("format d’échantillon non géré : {other}")),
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

/// Le mélange des deux pistes.
pub fn mix(mic: &[f32], system: &[f32]) -> Vec<f32> {
    mic.iter().zip(system).map(|(a, b)| (a + b).clamp(-1.0, 1.0)).collect()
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
