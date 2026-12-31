//! Une sortie son : le haut-parleur par défaut, ou une sortie nommée, avec sa file d'échantillons.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use crate::voice::resample::Upsampler;
use crate::voice::stream_trouble::{stops_stream, Trouble};

/// Pourquoi une sortie ne s'est pas ouverte.
pub enum Fault {
    NoAnswer,
    NoDevice,
    Missing(String),
    Format(String),
    Driver(String),
}

#[derive(Default)]
struct Queue {
    samples: Mutex<VecDeque<f32>>,
    empty: Condvar,
    /// Périphérique perdu (casque débranché…).
    lost: AtomicBool,
}

pub struct Output {
    queue: Arc<Queue>,
    upsampler: Upsampler,
    /// Ferme le flux, qui vit dans son propre fil (il n'est pas `Send` partout).
    _stop: mpsc::Sender<()>,
}

impl Output {
    /// Ouvre la sortie par défaut (`None`) ou celle de ce nom, pour un son à `from` échantillons par seconde.
    pub fn open(device: Option<&str>, from: u32) -> Result<Self, Fault> {
        let device = device.map(str::to_string);
        let queue = Arc::new(Queue::default());
        let (stop, stopped) = mpsc::channel::<()>();
        let (ready, opened) = mpsc::sync_channel(1);
        let shared = Arc::clone(&queue);
        std::thread::spawn(move || match open_stream(shared, device.as_deref()) {
            Ok((stream, rate)) => {
                let _ = ready.send(Ok(rate));
                let _ = stopped.recv();
                drop(stream);
            }
            Err(fault) => {
                let _ = ready.send(Err(fault));
            }
        });
        let rate = opened.recv_timeout(Duration::from_secs(10)).map_err(|_| Fault::NoAnswer)??;
        Ok(Self { queue, upsampler: Upsampler::new(from, rate), _stop: stop })
    }

    pub fn lost(&self) -> bool {
        self.queue.lost.load(Ordering::SeqCst)
    }

    pub fn push(&mut self, samples: &[f32]) {
        let mut converted = Vec::new();
        self.upsampler.process(samples, &mut converted);
        if let Ok(mut queue) = self.queue.samples.lock() {
            queue.extend(converted);
        }
    }

    /// Le reste de la conversion part avec la fin de la phrase.
    pub fn finish(&mut self) {
        let mut rest = Vec::new();
        self.upsampler.finish(&mut rest);
        if let Ok(mut queue) = self.queue.samples.lock() {
            queue.extend(rest);
        }
    }

    pub fn clear(&mut self) {
        self.upsampler.reset();
        if let Ok(mut queue) = self.queue.samples.lock() {
            queue.clear();
        }
    }

    /// Attend que la file soit jouée, au plus `timeout`. Une sortie perdue ne fait rien attendre.
    pub fn drained(&self, timeout: Duration) -> bool {
        if self.lost() {
            return true;
        }
        let Ok(queue) = self.queue.samples.lock() else { return true };
        self.queue.empty.wait_timeout_while(queue, timeout, |queue| !queue.is_empty()).map_or(true, |(queue, _)| queue.is_empty())
    }

    pub fn empty(&self) -> bool {
        self.queue.samples.lock().map_or(true, |queue| queue.is_empty())
    }
}

/// Ce que dit le pilote d'un incident.
pub fn trouble(kind: cpal::ErrorKind) -> Trouble {
    match kind {
        cpal::ErrorKind::Xrun => Trouble::Overload,
        cpal::ErrorKind::DeviceChanged => Trouble::DeviceChanged,
        cpal::ErrorKind::RealtimeDenied => Trouble::NoRealtime,
        _ => Trouble::Broken,
    }
}

/// Ouvre la sortie à son taux natif : la voix y est convertie ici, avec soin ; la conversion au vol du système laisse
/// des aigus parasites, un grésillement.
fn open_stream(queue: Arc<Queue>, name: Option<&str>) -> Result<(cpal::Stream, u32), Fault> {
    use cpal::SampleFormat;
    let driver = |error: cpal::Error| Fault::Driver(error.to_string());
    let device = match name {
        None => cpal::default_host().default_output_device().ok_or(Fault::NoDevice)?,
        Some(name) => super::meeting_bridge::output_device(name).ok_or_else(|| Fault::Missing(name.to_string()))?,
    };
    let supported = device.default_output_config().map_err(driver)?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let stream = match format {
        SampleFormat::F32 => build::<f32>(&device, &config, queue),
        SampleFormat::I16 => build::<i16>(&device, &config, queue),
        SampleFormat::I32 => build::<i32>(&device, &config, queue),
        SampleFormat::U16 => build::<u16>(&device, &config, queue),
        other => return Err(Fault::Format(other.to_string())),
    }
    .map_err(driver)?;
    stream.play().map_err(driver)?;
    Ok((stream, config.sample_rate))
}

fn build<T>(device: &cpal::Device, config: &cpal::StreamConfig, queue: Arc<Queue>) -> Result<cpal::Stream, cpal::Error>
where
    T: cpal::SizedSample + cpal::FromSample<f32>,
{
    let channels = usize::from(config.channels).max(1);
    let errors = Arc::clone(&queue);
    device.build_output_stream(
        *config,
        move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
            // Un verrou pris : du silence plutôt qu'un fil audio en attente. L'autre fil ne le tient qu'un instant.
            let Ok(mut samples) = queue.samples.lock() else { return out.fill(T::from_sample(0.0)) };
            for frame in out.chunks_mut(channels) {
                frame.fill(T::from_sample(samples.pop_front().unwrap_or(0.0)));
            }
            if samples.is_empty() {
                queue.empty.notify_all();
            }
        },
        move |error| {
            log::warn!("haut-parleur : {error}");
            if stops_stream(trouble(error.kind())) {
                errors.lost.store(true, Ordering::SeqCst);
            }
        },
        None,
    )
}
