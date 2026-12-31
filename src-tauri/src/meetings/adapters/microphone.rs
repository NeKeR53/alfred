//! Les appareils du son d’une réunion (cpal) : le micro et le son du système, chacun gardé ouvert sur son fil.

use std::sync::mpsc as std_mpsc;
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};

use crate::meetings::capture::Queue;
use crate::voice::api::audio::{downmix, Resampler, SAMPLE_RATE};

/// Pourquoi un flux ne donne pas de son.
pub(crate) enum Cause {
    /// Le son du système n’a pas été demandé.
    Disabled,
    NoOutput,
    NoInput,
    Format(SampleFormat),
    System(String),
}

fn system(error: impl std::error::Error) -> Cause {
    Cause::System(error.to_string())
}

/// Les essais disent une panne en clair.
#[cfg(test)]
impl From<&str> for Cause {
    fn from(error: &str) -> Self {
        Self::System(error.into())
    }
}

/// Réponse d’un fil d’ouverture, et de quoi fermer son flux.
pub(in crate::meetings) type Opening = (std_mpsc::Receiver<Result<Queue, Cause>>, std_mpsc::Sender<()>, std::thread::JoinHandle<()>);

/// Ouvre un flux sur son propre fil, qui le garde jusqu’à la fermeture.
fn open_on_thread(name: &str, open: impl FnOnce(Queue) -> Result<cpal::Stream, Cause> + Send + 'static) -> Result<Opening, String> {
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

/// Le micro par défaut, sur son fil.
pub(in crate::meetings) fn mic(errors: Arc<Mutex<Vec<String>>>) -> Result<Opening, String> {
    open_on_thread("alfred-meeting-mic", move |queue| open_mic(queue, errors))
}

/// Le son de la sortie par défaut, sur son fil.
pub(in crate::meetings) fn system_sound(errors: Arc<Mutex<Vec<String>>>) -> Result<Opening, String> {
    open_on_thread("alfred-meeting-system", move |queue| {
        let device = cpal::default_host().default_output_device().ok_or(Cause::NoOutput)?;
        let config = device.default_output_config().map_err(system)?;
        open_stream(&device, config, queue, errors, "son du système")
    })
}

/// Copie d’essai (AP-185) : une file remplie d’un son inventé, sans aucun appareil.
pub(in crate::meetings) fn invented() -> Opening {
    let queue = Queue::default();
    let (ready, answer) = std_mpsc::channel();
    let _ = ready.send(Ok(queue.clone()));
    let (stop, thread) = crate::kernel::liveness::invented_sound(SAMPLE_RATE, move |samples| {
        if let Ok(mut queue) = queue.lock() {
            queue.extend(samples);
        }
    });
    (answer, stop, thread)
}

/// Le micro par défaut du moment.
fn open_mic(queue: Queue, errors: Arc<Mutex<Vec<String>>>) -> Result<cpal::Stream, Cause> {
    let device = cpal::default_host().default_input_device().ok_or(Cause::NoInput)?;
    let config = device.default_input_config().map_err(system)?;
    open_stream(&device, config, queue, errors, "micro")
}

fn open_stream(
    device: &cpal::Device,
    supported: cpal::SupportedStreamConfig,
    queue: Queue,
    errors: Arc<Mutex<Vec<String>>>,
    what: &'static str,
) -> Result<cpal::Stream, Cause> {
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let stream = match format {
        SampleFormat::F32 => build::<f32>(device, &config, queue, errors, what),
        SampleFormat::I16 => build::<i16>(device, &config, queue, errors, what),
        SampleFormat::I32 => build::<i32>(device, &config, queue, errors, what),
        SampleFormat::U16 => build::<u16>(device, &config, queue, errors, what),
        format => return Err(Cause::Format(format)),
    }
    .map_err(system)?;
    stream.play().map_err(system)?;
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
