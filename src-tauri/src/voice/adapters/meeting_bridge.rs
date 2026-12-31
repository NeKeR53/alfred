//! Les périphériques et les deux flux du micro de réunion : entrée par défaut → micro virtuel.

use std::sync::mpsc as std_mpsc;
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use super::speaker::trouble;
use crate::voice::meeting_mic::{Buffer, MAX_BUFFER_MS, START_TIMEOUT};
use crate::voice::resample::Upsampler;
use crate::voice::stream_trouble::stops_stream;

/// Pourquoi le pont ne s’est pas ouvert.
pub enum Fault {
    NoMicrophone,
    /// Le micro par défaut est refusé par l’appelant : son nom.
    Refused(String),
    Missing(String),
    Format(String),
    Driver(String),
    /// Pas de réponse en [`START_TIMEOUT`].
    NoAnswer,
}

/// Le flux qui s’est arrêté, et ce que dit le pilote.
#[derive(Clone)]
pub enum Stopped {
    Input(String),
    Output(String),
}

type Failure = Arc<Mutex<Option<Stopped>>>;

fn driver(error: impl std::fmt::Display) -> Fault {
    Fault::Driver(error.to_string())
}

fn name_of(device: &cpal::Device) -> Option<String> {
    device.description().ok().map(|description| description.name().to_string())
}

/// Noms des sorties du système. Lit le système (quelques millisecondes) : hors du fil principal.
pub fn output_names() -> Vec<String> {
    let Ok(devices) = cpal::default_host().output_devices() else { return Vec::new() };
    devices.filter_map(|device| name_of(&device)).collect()
}

/// La sortie de ce nom.
pub fn output_device(name: &str) -> Option<cpal::Device> {
    cpal::default_host().output_devices().ok()?.find(|device| name_of(device).as_deref() == Some(name))
}

/// Le pont ouvert : de quoi l’arrêter, et sa panne s’il en a une.
pub struct Bridge {
    pub device: String,
    pub input: String,
    failed: Failure,
    stop: std_mpsc::Sender<()>,
}

impl Bridge {
    pub fn stopped(&self) -> Option<Stopped> {
        self.failed.lock().ok()?.clone()
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        let _ = self.stop.send(());
    }
}

/// Ouvre le pont vers `device`, sauf si `refused` écarte le micro par défaut. Bloquant (jusqu’à [`START_TIMEOUT`]) : hors
/// du fil principal.
pub fn open(device: &str, refused: fn(&str) -> bool) -> Result<Bridge, Fault> {
    let failed = Failure::default();
    let (ready_tx, ready_rx) = std_mpsc::sync_channel::<Result<String, Fault>>(1);
    let (stop_tx, stop_rx) = std_mpsc::channel::<()>();
    let name = device.to_string();
    let errors = failed.clone();
    std::thread::Builder::new()
        .name("alfred-meeting-mic".into())
        .spawn(move || {
            let opened = (|| -> Result<(cpal::Stream, cpal::Stream, String), Fault> {
                let host = cpal::default_host();
                let input = host.default_input_device().ok_or(Fault::NoMicrophone)?;
                let input_name = name_of(&input).unwrap_or_default();
                if refused(&input_name) {
                    return Err(Fault::Refused(input_name));
                }
                let output = output_device(&name).ok_or_else(|| Fault::Missing(name.clone()))?;
                let out_config = output.default_output_config().map_err(driver)?;
                let out_rate = out_config.sample_rate();
                let out_channels = usize::from(out_config.channels());
                let buffer = Arc::new(Buffer::default());
                let max = (out_rate * MAX_BUFFER_MS / 1_000) as usize;
                let in_config = input.default_input_config().map_err(driver)?;
                let in_stream = build_input(&input, in_config, out_rate, buffer.clone(), max, errors.clone())?;
                let out_stream = build_output(&output, out_config, out_channels, buffer, errors.clone())?;
                in_stream.play().map_err(driver)?;
                out_stream.play().map_err(driver)?;
                Ok((in_stream, out_stream, input_name))
            })();
            match opened {
                Ok((in_stream, out_stream, input_name)) => {
                    let _ = ready_tx.send(Ok(input_name));
                    let _ = stop_rx.recv();
                    drop(in_stream);
                    drop(out_stream);
                }
                Err(fault) => {
                    let _ = ready_tx.send(Err(fault));
                }
            }
        })
        .map_err(driver)?;
    match ready_rx.recv_timeout(START_TIMEOUT) {
        Ok(Ok(input)) => Ok(Bridge { device: device.to_string(), input, failed, stop: stop_tx }),
        Ok(Err(fault)) => Err(fault),
        Err(_) => {
            let _ = stop_tx.send(());
            Err(Fault::NoAnswer)
        }
    }
}

fn build_input(
    device: &cpal::Device,
    supported: cpal::SupportedStreamConfig,
    out_rate: u32,
    buffer: Arc<Buffer>,
    max: usize,
    failed: Failure,
) -> Result<cpal::Stream, Fault> {
    use cpal::SampleFormat;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    match format {
        SampleFormat::F32 => input_stream::<f32>(device, &config, out_rate, buffer, max, failed),
        SampleFormat::I16 => input_stream::<i16>(device, &config, out_rate, buffer, max, failed),
        SampleFormat::I32 => input_stream::<i32>(device, &config, out_rate, buffer, max, failed),
        SampleFormat::U16 => input_stream::<u16>(device, &config, out_rate, buffer, max, failed),
        other => return Err(Fault::Format(other.to_string())),
    }
    .map_err(driver)
}

fn input_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    out_rate: u32,
    buffer: Arc<Buffer>,
    max: usize,
    failed: Failure,
) -> Result<cpal::Stream, cpal::Error>
where
    T: cpal::SizedSample,
    f32: cpal::FromSample<T>,
{
    let channels = usize::from(config.channels).max(1);
    let mut converter = Upsampler::new(config.sample_rate, out_rate);
    let (mut mono, mut converted) = (Vec::new(), Vec::new());
    device.build_input_stream(
        *config,
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            mono.clear();
            mono.extend(data.chunks(channels).map(|frame| frame.iter().map(|s| s.to_sample::<f32>()).sum::<f32>() / channels as f32));
            converted.clear();
            converter.process(&mono, &mut converted);
            buffer.push(&converted, max);
        },
        move |error| {
            if stops_stream(trouble(error.kind())) {
                if let Ok(mut failed) = failed.lock() {
                    failed.get_or_insert_with(|| Stopped::Input(error.to_string()));
                }
            }
        },
        None,
    )
}

fn build_output(
    device: &cpal::Device,
    supported: cpal::SupportedStreamConfig,
    channels: usize,
    buffer: Arc<Buffer>,
    failed: Failure,
) -> Result<cpal::Stream, Fault> {
    use cpal::SampleFormat;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    match format {
        SampleFormat::F32 => output_stream::<f32>(device, &config, channels, buffer, failed),
        SampleFormat::I16 => output_stream::<i16>(device, &config, channels, buffer, failed),
        SampleFormat::I32 => output_stream::<i32>(device, &config, channels, buffer, failed),
        SampleFormat::U16 => output_stream::<u16>(device, &config, channels, buffer, failed),
        other => return Err(Fault::Format(other.to_string())),
    }
    .map_err(driver)
}

fn output_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    channels: usize,
    buffer: Arc<Buffer>,
    failed: Failure,
) -> Result<cpal::Stream, cpal::Error>
where
    T: cpal::SizedSample + cpal::FromSample<f32>,
{
    device.build_output_stream(
        *config,
        move |out: &mut [T], _: &cpal::OutputCallbackInfo| buffer.fill(out, channels, |sample| T::from_sample(sample)),
        move |error| {
            if stops_stream(trouble(error.kind())) {
                if let Ok(mut failed) = failed.lock() {
                    failed.get_or_insert_with(|| Stopped::Output(error.to_string()));
                }
            }
        },
        None,
    )
}
