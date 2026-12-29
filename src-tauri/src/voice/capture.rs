//! Capture micro : la source ([`AudioSource`]) pousse du mono (16 kHz pour la dictée) dans un
//! [`CaptureSink`], qui accumule le tampon de l'appui et publie le niveau sonore.

use crate::voice::audio::{self, Resampler};
use crate::voice::engine::VoiceEvent;
use crate::voice::VoiceError;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::sync::mpsc as std_mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::sync::broadcast;

/// Niveaux publiés par seconde, pour l'orbe : un toutes les 50 ms.
const LEVELS_PER_SECOND: usize = 20;
/// Hors app empaquetée, sans permission micro, CoreAudio bloque l'ouverture du flux
/// indéfiniment (vu sur macOS 27) : on rend la main avec une erreur plutôt que de geler
/// le push-to-talk.
const START_TIMEOUT: Duration = Duration::from_secs(5);
/// Fermer un flux prend quelques millisecondes.
const CLOSE_TIMEOUT: Duration = Duration::from_millis(if cfg!(test) { 200 } else { 2_000 });

/// Une source audio. `start` ouvre le flux et rend la main dès qu'il tourne ; les
/// échantillons arrivent ensuite dans `sink` depuis le thread de la source.
pub trait AudioSource: Send + Sync {
    fn start(&self, sink: CaptureSink) -> Result<Box<dyn ActiveCapture>, VoiceError>;
}

/// Un flux ouvert. `stop` le ferme ; aucun échantillon n'arrive plus ensuite.
pub trait ActiveCapture: Send {
    fn stop(self: Box<Self>);
}

/// Destination des échantillons d'un appui, partagée entre la source et le moteur.
#[derive(Clone)]
pub struct CaptureSink {
    inner: Arc<SinkInner>,
}

struct SinkInner {
    /// Fréquence des échantillons reçus : 16 kHz pour la dictée.
    rate: u32,
    samples: Mutex<Vec<f32>>,
    level: Mutex<LevelMeter>,
    events: broadcast::Sender<VoiceEvent>,
}

#[derive(Default)]
struct LevelMeter {
    sum_squares: f64,
    count: usize,
}

impl CaptureSink {
    #[cfg(test)]
    pub(crate) fn new(events: broadcast::Sender<VoiceEvent>) -> Self {
        Self::at(events, audio::SAMPLE_RATE)
    }

    /// Une capture à une autre fréquence que celle de la dictée : une voix à imiter (AP-169).
    pub(crate) fn at(events: broadcast::Sender<VoiceEvent>, rate: u32) -> Self {
        Self {
            inner: Arc::new(SinkInner {
                rate,
                samples: Mutex::new(Vec::new()),
                level: Mutex::new(LevelMeter::default()),
                events,
            }),
        }
    }

    /// Ajoute des échantillons mono, à la fréquence de la capture, et publie le niveau toutes les 50 ms.
    pub fn push(&self, samples: &[f32]) {
        crate::watchman::recording_beat();
        let window = self.inner.rate as usize / LEVELS_PER_SECOND;
        self.inner
            .samples
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(samples);
        let mut levels = Vec::new();
        {
            let mut meter = self
                .inner
                .level
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            for &sample in samples {
                meter.sum_squares += f64::from(sample) * f64::from(sample);
                meter.count += 1;
                if meter.count == window {
                    levels.push((meter.sum_squares / window as f64).sqrt() as f32);
                    *meter = LevelMeter::default();
                }
            }
        }
        for rms in levels {
            let _ = self.inner.events.send(VoiceEvent::Level { rms });
        }
    }

    /// Signale une erreur survenue dans le thread de la source.
    pub fn report_error(&self, message: String) {
        let _ = self.inner.events.send(VoiceEvent::Error { message });
    }

    /// Copie du tampon accumulé depuis l'appui.
    pub(crate) fn snapshot(&self) -> Vec<f32> {
        self.inner
            .samples
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Copie des échantillons arrivés après les `from` premiers ; le tampon reste entier.
    pub(crate) fn since(&self, from: usize) -> Vec<f32> {
        self.inner.samples.lock().unwrap_or_else(PoisonError::into_inner).get(from..).unwrap_or_default().to_vec()
    }

    pub(crate) fn len(&self) -> usize {
        self.inner
            .samples
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    /// Vide le tampon et rend son contenu.
    pub(crate) fn take(&self) -> Vec<f32> {
        std::mem::take(
            &mut *self
                .inner
                .samples
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        )
    }
}

/// Micro par défaut du système, via `cpal` (CoreAudio sur macOS).
///
/// Le flux `cpal` n'est pas `Send` sur toutes les plateformes : il vit dans un thread
/// dédié, piloté par un canal, pour que le moteur reste `Send + Sync`.
#[derive(Debug, Default)]
pub struct CpalSource;

struct CpalCapture {
    stop: std_mpsc::Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl AudioSource for CpalSource {
    fn start(&self, sink: CaptureSink) -> Result<Box<dyn ActiveCapture>, VoiceError> {
        if crate::watchman::trial_sound() {
            let (stop, thread) = crate::watchman::invented_sound(sink.inner.rate, move |samples| sink.push(samples));
            return Ok(Box::new(CpalCapture { stop, thread: Some(thread) }));
        }
        let (ready_tx, ready_rx) = std_mpsc::sync_channel(1);
        let (stop_tx, stop_rx) = std_mpsc::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("argos-voice-capture".into())
            .spawn(move || match open_default_input(sink) {
                Ok(stream) => {
                    let _ = ready_tx.send(Ok(()));
                    // Bloque jusqu'à `stop` ou l'abandon de la capture.
                    let _ = stop_rx.recv();
                    drop(stream);
                }
                Err(error) => {
                    let _ = ready_tx.send(Err(error));
                }
            })
            .map_err(|error| VoiceError::Capture(error.to_string()))?;
        match ready_rx.recv_timeout(START_TIMEOUT) {
            Ok(Ok(())) => Ok(Box::new(CpalCapture {
                stop: stop_tx,
                thread: Some(thread),
            })),
            Ok(Err(error)) => Err(error),
            // Le thread reste bloqué dans CoreAudio ; s'il finit par ouvrir le flux, il le
            // referme aussitôt, puisque `stop_tx` est lâché ici.
            Err(std_mpsc::RecvTimeoutError::Timeout) => Err(VoiceError::Capture(crate::i18n::fr(format!(
                "le micro ne répond pas après {} s (permission micro de macOS refusée ou \
                 en attente ?)",
                START_TIMEOUT.as_secs()
            )))),
            Err(std_mpsc::RecvTimeoutError::Disconnected) => Err(VoiceError::Capture(
                crate::i18n::fr("le thread de capture s'est arrêté").into(),
            )),
        }
    }
}

/// Attend la fin du fil d’un flux qui se ferme, au plus [`CLOSE_TIMEOUT`]. Un pilote peut ne jamais rendre la main (casque
/// débranché, WASAPI) : sans borne, « Arrêter » ne revenait pas, le verrou de la voix restait pris et Alfred n’entendait
/// plus rien. Le fil abandonné finit seul ; son flux n’écrit plus que dans un tampon oublié. `false` : abandonné.
pub(crate) fn closed(thread: std::thread::JoinHandle<()>) -> bool {
    let asked = std::time::Instant::now();
    while !thread.is_finished() {
        if asked.elapsed() >= CLOSE_TIMEOUT {
            log::warn!("Le son ne se ferme pas après {} s : son fil est abandonné.", CLOSE_TIMEOUT.as_secs_f32());
            return false;
        }
        std::thread::park_timeout(Duration::from_millis(5));
    }
    let _ = thread.join();
    true
}

impl ActiveCapture for CpalCapture {
    fn stop(mut self: Box<Self>) {
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() {
            closed(thread);
        }
    }
}

fn open_default_input(sink: CaptureSink) -> Result<cpal::Stream, VoiceError> {
    let capture_error = |error: cpal::Error| VoiceError::Capture(error.to_string());
    let device = cpal::default_host()
        .default_input_device()
        .ok_or_else(|| VoiceError::Capture(crate::i18n::fr("aucun périphérique d'entrée").into()))?;
    let supported = device.default_input_config().map_err(capture_error)?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let stream = match format {
        SampleFormat::F32 => build::<f32>(&device, &config, sink),
        SampleFormat::I16 => build::<i16>(&device, &config, sink),
        SampleFormat::I32 => build::<i32>(&device, &config, sink),
        SampleFormat::U16 => build::<u16>(&device, &config, sink),
        other => {
            return Err(VoiceError::Capture(crate::i18n::fr(format!(
                "format d'échantillon non géré : {other}"
            ))));
        }
    }
    .map_err(capture_error)?;
    stream.play().map_err(capture_error)?;
    Ok(stream)
}

fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    sink: CaptureSink,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels);
    let mut resampler = Resampler::to(config.sample_rate, sink.inner.rate);
    // Tampons réutilisés d'un rappel à l'autre : pas d'allocation dans le thread audio.
    let mut converted = Vec::new();
    let mut mono = Vec::new();
    let mut resampled = Vec::new();
    let errors = sink.clone();
    device.build_input_stream(
        *config,
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            converted.clear();
            converted.extend(data.iter().map(|&sample| sample.to_sample::<f32>()));
            mono.clear();
            audio::downmix(&converted, channels, &mut mono);
            resampled.clear();
            resampler.process(&mono, &mut resampled);
            sink.push(&resampled);
        },
        move |error| errors.report_error(format!("flux micro : {error}")),
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un pilote qui ne ferme jamais son flux : « Arrêter » rend quand même la main, à temps.
    #[test]
    fn a_stream_that_never_closes_does_not_hold_the_stop() {
        let (stop, stopped) = std_mpsc::channel::<()>();
        let (release, blocked) = std_mpsc::channel::<()>();
        let thread = std::thread::spawn(move || {
            let _ = stopped.recv();
            let _ = blocked.recv();
        });
        let asked = std::time::Instant::now();
        Box::new(CpalCapture { stop, thread: Some(thread) }).stop();
        assert!(asked.elapsed() < Duration::from_secs(1), "{:?}", asked.elapsed());
        drop(release);
        assert!(closed(std::thread::spawn(|| ())), "un flux sain se ferme normalement");
    }

    #[test]
    fn a_poisoned_buffer_keeps_working() {
        let (events, _rx) = broadcast::channel(64);
        let sink = CaptureSink::new(events);
        sink.push(&[0.1; 10]);
        // Une panique pendant que le tampon est tenu l’empoisonne ; son contenu reste valide.
        let inner = sink.inner.clone();
        let _ = std::thread::spawn(move || {
            let _held = inner.samples.lock().unwrap();
            panic!("panique volontaire");
        })
        .join();
        assert!(sink.inner.samples.is_poisoned());
        sink.push(&[0.2; 5]);
        assert_eq!(sink.len(), 15);
        assert_eq!(sink.take().len(), 15);
        assert!(sink.snapshot().is_empty());
    }

    #[test]
    fn the_sink_accumulates_and_publishes_levels() {
        let (events, mut rx) = broadcast::channel(64);
        let sink = CaptureSink::new(events);
        // 120 ms en trois morceaux : deux fenêtres complètes de 50 ms, 20 ms en attente.
        sink.push(&vec![0.5; 700]);
        sink.push(&vec![0.5; 700]);
        sink.push(&vec![0.0; 520]);
        assert_eq!(sink.len(), 1_920);

        let mut levels = Vec::new();
        while let Ok(VoiceEvent::Level { rms }) = rx.try_recv() {
            levels.push(rms);
        }
        assert_eq!(levels.len(), 2);
        assert!((levels[0] - 0.5).abs() < 1e-6);
        // 600 échantillons à 0,5 puis 200 de silence.
        assert!((levels[1] - (0.25f32 * 600.0 / 800.0).sqrt()).abs() < 1e-6);

        assert_eq!(sink.snapshot().len(), 1_920);
        assert_eq!(sink.take().len(), 1_920);
        assert_eq!(sink.len(), 0);
    }
}
