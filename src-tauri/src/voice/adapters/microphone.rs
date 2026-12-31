//! Le micro par défaut du système, via `cpal` (CoreAudio sur macOS).
//!
//! Le flux `cpal` n'est pas `Send` sur toutes les plateformes : il vit dans un thread dédié, piloté par un canal, pour que
//! le moteur reste `Send + Sync`.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::sync::mpsc as std_mpsc;

use crate::voice::audio::{self, Resampler};
use crate::voice::capture::{ActiveCapture, CaptureSink, START_TIMEOUT};

/// Pourquoi le micro ne s'est pas ouvert.
pub enum Fault {
    NoDevice,
    Format(String),
    Driver(String),
    /// Pas de réponse en [`START_TIMEOUT`].
    NoAnswer,
    ThreadGone,
}

/// Un flux qui vit dans son fil : le signal d'arrêt, puis l'attente de sa fin.
pub struct Stream {
    stop: std_mpsc::Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Stream {
    pub fn new(stop: std_mpsc::Sender<()>, thread: std::thread::JoinHandle<()>) -> Self {
        Self { stop, thread: Some(thread) }
    }
}

impl ActiveCapture for Stream {
    fn stop(mut self: Box<Self>) {
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() {
            crate::voice::api::closed(thread);
        }
    }
}

pub fn open(sink: CaptureSink) -> Result<Stream, Fault> {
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
        .map_err(|error| Fault::Driver(error.to_string()))?;
    match ready_rx.recv_timeout(START_TIMEOUT) {
        Ok(Ok(())) => Ok(Stream::new(stop_tx, thread)),
        Ok(Err(fault)) => Err(fault),
        // Le thread reste bloqué dans CoreAudio ; s'il finit par ouvrir le flux, il le
        // referme aussitôt, puisque `stop_tx` est lâché ici.
        Err(std_mpsc::RecvTimeoutError::Timeout) => Err(Fault::NoAnswer),
        Err(std_mpsc::RecvTimeoutError::Disconnected) => Err(Fault::ThreadGone),
    }
}

fn open_default_input(sink: CaptureSink) -> Result<cpal::Stream, Fault> {
    let driver = |error: cpal::Error| Fault::Driver(error.to_string());
    let device = cpal::default_host().default_input_device().ok_or(Fault::NoDevice)?;
    let supported = device.default_input_config().map_err(driver)?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let stream = match format {
        SampleFormat::F32 => build::<f32>(&device, &config, sink),
        SampleFormat::I16 => build::<i16>(&device, &config, sink),
        SampleFormat::I32 => build::<i32>(&device, &config, sink),
        SampleFormat::U16 => build::<u16>(&device, &config, sink),
        other => return Err(Fault::Format(other.to_string())),
    }
    .map_err(driver)?;
    stream.play().map_err(driver)?;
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
    let mut resampler = Resampler::to(config.sample_rate, sink.rate());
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
        move |error| errors.stream_failed(&error.to_string()),
        None,
    )
}
