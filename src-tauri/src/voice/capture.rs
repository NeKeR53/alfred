//! Capture micro : la source ([`AudioSource`]) pousse du mono (16 kHz pour la dictée) dans un
//! [`CaptureSink`], qui accumule le tampon de l'appui et publie le niveau sonore.

use crate::voice::adapters::microphone::{self, Fault};
use crate::voice::engine::VoiceEvent;
use crate::voice::VoiceError;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::sync::broadcast;

/// Niveaux publiés par seconde, pour l'orbe : un toutes les 50 ms.
const LEVELS_PER_SECOND: usize = 20;
/// Hors app empaquetée, sans permission micro, CoreAudio bloque l'ouverture du flux
/// indéfiniment (vu sur macOS 27) : on rend la main avec une erreur plutôt que de geler
/// le push-to-talk.
pub(crate) const START_TIMEOUT: Duration = Duration::from_secs(5);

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
        Self::at(events, crate::voice::audio::SAMPLE_RATE)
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

    pub(crate) fn rate(&self) -> u32 {
        self.inner.rate
    }

    /// Le pilote a signalé une erreur pendant la capture.
    pub(crate) fn stream_failed(&self, error: &str) {
        self.report_error(format!("flux micro : {error}"));
    }

    /// Ajoute des échantillons mono, à la fréquence de la capture, et publie le niveau toutes les 50 ms.
    pub fn push(&self, samples: &[f32]) {
        crate::kernel::liveness::recording_beat();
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

/// Micro par défaut du système.
#[derive(Debug, Default)]
pub struct CpalSource;

impl AudioSource for CpalSource {
    fn start(&self, sink: CaptureSink) -> Result<Box<dyn ActiveCapture>, VoiceError> {
        if crate::kernel::liveness::trial_sound() {
            let (stop, thread) = crate::kernel::liveness::invented_sound(sink.rate(), move |samples| sink.push(samples));
            return Ok(Box::new(microphone::Stream::new(stop, thread)));
        }
        match microphone::open(sink) {
            Ok(stream) => Ok(Box::new(stream)),
            Err(fault) => Err(VoiceError::Capture(said(fault))),
        }
    }
}

/// Ce que l’utilisateur lit quand le micro ne s’ouvre pas.
fn said(fault: Fault) -> String {
    match fault {
        Fault::NoDevice => crate::kernel::i18n::fr("aucun périphérique d'entrée").into(),
        Fault::Format(format) => crate::kernel::i18n::fr(format!("format d'échantillon non géré : {format}")),
        Fault::Driver(error) => error,
        Fault::NoAnswer => crate::kernel::i18n::fr(format!(
            "le micro ne répond pas après {} s (permission micro de macOS refusée ou \
             en attente ?)",
            START_TIMEOUT.as_secs()
        )),
        Fault::ThreadGone => crate::kernel::i18n::fr("le thread de capture s'est arrêté").into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::api::closed;
    use std::sync::mpsc as std_mpsc;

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
        Box::new(microphone::Stream::new(stop, thread)).stop();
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
