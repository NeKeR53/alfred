//! Le processus de la voix d'Alfred : l'exécutable relancé avec [`WORKER_FLAG`], qui garde Qwen3-TTS et la voix clonée
//! chargés (crate `qwentts-sys`), calcule les phrases et les joue. Une panne du pilote graphique ne fait tomber que lui.
//!
//! Lignes JSON sur l'entrée :
//! - `{"op": "prepare", "text": "…"}` : calcule la phrase d'avance, sans la dire (aucune réponse) ;
//! - `{"op": "say", "id": 3, "text": "…"}` : dit la phrase, calculée d'avance si elle a été préparée ;
//! - `{"op": "stop"}` : coupe la phrase en cours, oublie celles en attente et ce qui a été préparé.
//!
//! Chaque « say » reçoit une ligne : `{"id": 3, "ok": true}`, `{"id": 3, "interrupted": true}` ou
//! `{"id": 3, "error": "…"}`. `{"ready": true}` (ou `{"ready": false, "error": "…"}`) annonce que le modèle est chargé
//! et préchauffé. La fin de l'entrée (Alfred arrêté) termine le processus.
//!
//! Un fil calcule les phrases dans l'ordre, un autre les dit dans l'ordre : la suivante se calcule pendant que la
//! précédente est dite. La sortie reste ouverte et joue du silence entre deux phrases : sans cela, macOS met le
//! haut-parleur en veille et le réveil avale le début de la phrase suivante.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::Deserialize;
use serde_json::{json, Value};

use super::resample::Upsampler;

/// Premier argument ; suivent le modèle, son codec, l'enregistrement, son texte, la langue, puis `gpu` ou `cpu`.
pub const WORKER_FLAG: &str = "--speech-worker";
/// Sans nouveau morceau pendant ce temps, le calcul est tenu pour bloqué.
const STALL: Duration = Duration::from_secs(60);

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Command {
    Prepare { text: String },
    Say { id: u64, text: String },
    Stop,
}

enum Chunk {
    Samples(Vec<f32>),
    End,
    Failed(String),
}

/// Une phrase : son texte, et son audio au fil du calcul.
struct Sentence {
    text: String,
    sender: mpsc::Sender<Chunk>,
    receiver: Mutex<mpsc::Receiver<Chunk>>,
    cancelled: AtomicBool,
}

impl Sentence {
    fn new(text: &str) -> Arc<Self> {
        let (sender, receiver) = mpsc::channel();
        Arc::new(Self { text: text.into(), sender, receiver: Mutex::new(receiver), cancelled: AtomicBool::new(false) })
    }

    fn push(&self, chunk: Chunk) {
        let _ = self.sender.send(chunk);
    }
}

/// Ce qui produit et joue le son ; des faux dans les tests.
trait Synthesis {
    fn speak(&self, sentence: &Sentence) -> Result<(), String>;
}

pub(super) trait Player {
    fn feed(&mut self, samples: &[f32]) -> Result<(), String>;
    fn finish(&mut self);
    /// Attend que tout soit joué, au plus `timeout`.
    fn drained(&self, timeout: Duration) -> bool;
    fn clear(&mut self);
}

fn reply(message: Value) {
    let mut out = std::io::stdout().lock();
    if writeln!(out, "{message}").and_then(|()| out.flush()).is_err() {
        quit();
    }
}

/// Sort sans passer par les destructeurs globaux du moteur : un calcul peut encore être en cours.
fn quit() -> ! {
    #[cfg(unix)]
    // SAFETY : termine le processus, sans rien d'autre.
    unsafe {
        libc::_exit(0)
    }
    #[cfg(not(unix))]
    std::process::exit(0)
}

/// Le processus, jusqu'à la fin de son entrée.
pub fn main(args: Vec<std::ffi::OsString>) -> i32 {
    let [talker, codec, reference, text, language, mode] = &args[..] else { return 2 };
    let cpu_only = mode == "cpu";
    let (text, language) = (text.to_string_lossy(), language.to_string_lossy().into_owned());
    let loaded = load(Path::new(talker), Path::new(codec), Path::new(reference), &text, language, cpu_only);
    let failure = loaded.as_ref().err().cloned();
    reply(match &failure {
        None => json!({ "ready": true }),
        Some(error) => json!({ "ready": false, "error": error }),
    });
    let synthesis: Box<dyn Synthesis + Send> = match loaded {
        Ok(synthesis) => synthesis,
        Err(error) => Box::new(Broken(error)),
    };
    serve(std::io::stdin().lock(), synthesis, Box::new(Speakers::default()), cpu_only, Arc::new(reply));
    quit()
}

/// Le modèle n'a pas pu être chargé : chaque phrase le dit.
struct Broken(String);

impl Synthesis for Broken {
    fn speak(&self, _sentence: &Sentence) -> Result<(), String> {
        Err(self.0.clone())
    }
}

#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
fn load(talker: &Path, codec: &Path, reference: &Path, text: &str, language: String, cpu_only: bool) -> Result<Box<dyn Synthesis + Send>, String> {
    struct Qwen {
        engine: qwentts_sys::Engine,
        voice: qwentts_sys::Voice,
        language: String,
    }
    impl Synthesis for Qwen {
        fn speak(&self, sentence: &Sentence) -> Result<(), String> {
            self.engine
                .speak(
                    &self.voice,
                    &sentence.text,
                    &self.language,
                    |samples| {
                        sentence.push(Chunk::Samples(samples.to_vec()));
                        !sentence.cancelled.load(Ordering::SeqCst)
                    },
                    || sentence.cancelled.load(Ordering::SeqCst),
                )
                .map(|_| ())
        }
    }
    let samples = super::resample::read_wav(reference, qwentts_sys::RATE)?;
    let engine = qwentts_sys::Engine::load(talker, codec, cpu_only)?;
    let voice = engine.clone_voice(&samples, text)?;
    let qwen = Qwen { engine, voice, language };
    // Préchauffage : la première génération compile le calcul de la carte graphique.
    qwen.speak(&Sentence::new("Bonjour."))?;
    Ok(Box::new(qwen))
}

#[cfg(not(any(target_os = "macos", all(windows, target_arch = "x86_64"))))]
fn load(_: &Path, _: &Path, _: &Path, _: &str, _: String, _: bool) -> Result<Box<dyn Synthesis + Send>, String> {
    Err(crate::i18n::fr("la voix d'Alfred n'existe pas pour cet ordinateur").into())
}

/// `whole` : la phrase est dite une fois calculée en entier (processeur trop lent pour la diffuser sans trous).
fn serve(
    input: impl BufRead,
    synthesis: Box<dyn Synthesis + Send>,
    mut player: Box<dyn Player + Send>,
    whole: bool,
    reply: Arc<dyn Fn(Value) + Send + Sync>,
) {
    // Chaque « stop » ouvre une nouvelle époque : ce qui appartient à une époque passée n'est pas dit.
    let epoch = Arc::new(AtomicU64::new(0));
    let (to_generate, generating) = mpsc::channel::<Arc<Sentence>>();
    let (to_say, saying) = mpsc::channel::<(u64, u64, Arc<Sentence>)>();
    let generator = std::thread::spawn(move || {
        for sentence in generating {
            let result = if sentence.cancelled.load(Ordering::SeqCst) { Ok(()) } else { synthesis.speak(&sentence) };
            sentence.push(match result {
                Ok(()) => Chunk::End,
                Err(error) => Chunk::Failed(error),
            });
        }
    });
    let current = Arc::clone(&epoch);
    let speaker = std::thread::spawn(move || {
        for (id, said_in, sentence) in saying {
            let cut = || current.load(Ordering::SeqCst) != said_in;
            reply(match say(&sentence, player.as_mut(), whole, &cut) {
                Ok(true) => json!({ "id": id, "ok": true }),
                Ok(false) => json!({ "id": id, "interrupted": true }),
                Err(error) => json!({ "id": id, "error": error.replace('\n', " ") }),
            });
        }
    });
    let mut prepared: HashMap<String, Arc<Sentence>> = HashMap::new();
    // Phrases demandées : un « stop » arrête leur calcul.
    let mut live: VecDeque<Arc<Sentence>> = VecDeque::new();
    for line in input.lines().map_while(Result::ok) {
        let Ok(command) = serde_json::from_str::<Command>(&line) else { continue };
        match command {
            Command::Prepare { text } => {
                let text = text.trim();
                if !text.is_empty() && !prepared.contains_key(text) {
                    let sentence = Sentence::new(text);
                    prepared.insert(text.into(), Arc::clone(&sentence));
                    let _ = to_generate.send(sentence);
                }
            }
            Command::Say { id, text } => {
                let text = text.trim();
                let sentence = prepared.remove(text).unwrap_or_else(|| {
                    let sentence = Sentence::new(text);
                    let _ = to_generate.send(Arc::clone(&sentence));
                    sentence
                });
                live.retain(|sentence| Arc::strong_count(sentence) > 1);
                live.push_back(Arc::clone(&sentence));
                let _ = to_say.send((id, epoch.load(Ordering::SeqCst), sentence));
            }
            Command::Stop => {
                epoch.fetch_add(1, Ordering::SeqCst);
                for sentence in prepared.drain().map(|(_, sentence)| sentence).chain(live.drain(..)) {
                    sentence.cancelled.store(true, Ordering::SeqCst);
                }
            }
        }
    }
    drop((to_generate, to_say));
    if cfg!(test) {
        let _ = generator.join();
        let _ = speaker.join();
    }
}

/// Dit une phrase. `Ok(false)` : coupée.
fn say(sentence: &Sentence, player: &mut dyn Player, whole: bool, cut: &dyn Fn() -> bool) -> Result<bool, String> {
    if sentence.text.is_empty() {
        return Ok(!cut());
    }
    let receiver = sentence.receiver.lock().map_err(|_| crate::i18n::fr("synthèse interrompue").to_string())?;
    let mut held = Vec::new();
    let mut waited = Duration::ZERO;
    const TICK: Duration = Duration::from_millis(50);
    loop {
        if cut() {
            player.clear();
            return Ok(false);
        }
        match receiver.recv_timeout(TICK) {
            Ok(Chunk::Samples(samples)) => {
                waited = Duration::ZERO;
                if whole {
                    held.extend(samples);
                } else {
                    player.feed(&samples)?;
                }
            }
            Ok(Chunk::End) => break,
            Ok(Chunk::Failed(error)) => {
                player.clear();
                return Err(error);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                waited += TICK;
                if waited >= STALL {
                    return Err(crate::i18n::fr("la synthèse ne répond plus").into());
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(crate::i18n::fr("synthèse interrompue").into()),
        }
    }
    if !held.is_empty() {
        player.feed(&held)?;
    }
    player.finish();
    while !player.drained(TICK) {
        if cut() {
            player.clear();
            return Ok(false);
        }
    }
    Ok(!cut())
}

// ---------------------------------------------------------------------------------------------------------------
// Haut-parleur
// ---------------------------------------------------------------------------------------------------------------

#[derive(Default)]
struct Queue {
    samples: Mutex<VecDeque<f32>>,
    empty: Condvar,
    /// Périphérique perdu (casque débranché…) : la phrase suivante en rouvre un.
    lost: AtomicBool,
}

/// La sortie par défaut du système, ouverte à la première phrase.
#[derive(Default)]
pub(super) struct Speakers {
    output: Option<Output>,
}

struct Output {
    queue: Arc<Queue>,
    upsampler: Upsampler,
    /// Ferme le flux, qui vit dans son propre fil (il n'est pas `Send` partout).
    _stop: mpsc::Sender<()>,
}

impl Speakers {
    fn output(&mut self) -> Result<&mut Output, String> {
        if self.output.as_ref().is_none_or(|output| output.queue.lost.load(Ordering::SeqCst)) {
            self.output = None;
            self.output = Some(Output::open()?);
        }
        self.output.as_mut().ok_or_else(|| crate::i18n::fr("aucun haut-parleur").into())
    }
}

impl Player for Speakers {
    fn feed(&mut self, samples: &[f32]) -> Result<(), String> {
        let output = self.output()?;
        let mut converted = Vec::new();
        output.upsampler.process(samples, &mut converted);
        if let Ok(mut queue) = output.queue.samples.lock() {
            queue.extend(converted);
        }
        Ok(())
    }

    fn finish(&mut self) {
        if let Some(output) = &mut self.output {
            let mut rest = Vec::new();
            output.upsampler.finish(&mut rest);
            if let Ok(mut queue) = output.queue.samples.lock() {
                queue.extend(rest);
            }
        }
    }

    fn drained(&self, timeout: Duration) -> bool {
        let Some(output) = &self.output else { return true };
        if output.queue.lost.load(Ordering::SeqCst) {
            return true;
        }
        let Ok(queue) = output.queue.samples.lock() else { return true };
        output.queue.empty.wait_timeout_while(queue, timeout, |queue| !queue.is_empty()).map_or(true, |(queue, _)| queue.is_empty())
    }

    fn clear(&mut self) {
        if let Some(output) = &mut self.output {
            output.upsampler.reset();
            if let Ok(mut queue) = output.queue.samples.lock() {
                queue.clear();
            }
        }
    }
}

impl Output {
    fn open() -> Result<Self, String> {
        let queue = Arc::new(Queue::default());
        let (stop, stopped) = mpsc::channel::<()>();
        let (ready, opened) = mpsc::sync_channel(1);
        let shared = Arc::clone(&queue);
        std::thread::spawn(move || match open_stream(shared) {
            Ok((stream, rate)) => {
                let _ = ready.send(Ok(rate));
                let _ = stopped.recv();
                drop(stream);
            }
            Err(error) => {
                let _ = ready.send(Err(error));
            }
        });
        let rate = opened.recv_timeout(Duration::from_secs(10)).map_err(|_| crate::i18n::fr("le haut-parleur ne répond pas").to_string())??;
        Ok(Self { queue, upsampler: Upsampler::new(24_000, rate), _stop: stop })
    }
}

/// Ouvre la sortie à son taux natif : la voix y est convertie ici, avec soin ; la conversion au vol du système laisse
/// des aigus parasites, un grésillement.
fn open_stream(queue: Arc<Queue>) -> Result<(cpal::Stream, u32), String> {
    use cpal::SampleFormat;
    let failed = |error: cpal::Error| format!("haut-parleur indisponible : {error}");
    let device = cpal::default_host().default_output_device().ok_or(crate::i18n::fr("aucun haut-parleur"))?;
    let supported = device.default_output_config().map_err(failed)?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let stream = match format {
        SampleFormat::F32 => build::<f32>(&device, &config, queue),
        SampleFormat::I16 => build::<i16>(&device, &config, queue),
        SampleFormat::I32 => build::<i32>(&device, &config, queue),
        SampleFormat::U16 => build::<u16>(&device, &config, queue),
        other => return Err(crate::i18n::fr(format!("format de haut-parleur non géré : {other}"))),
    }
    .map_err(failed)?;
    stream.play().map_err(failed)?;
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
            eprintln!("haut-parleur : {error}");
            if closes_output(error.kind()) {
                errors.lost.store(true, Ordering::SeqCst);
            }
        },
        None,
    )
}

/// Le flux est-il perdu ? Une surcharge passagère (fréquente pendant le calcul de la voix), un changement de
/// périphérique suivi par le système ou une priorité refusée ne l'arrêtent pas : le fermer tronquerait la phrase.
fn closes_output(kind: cpal::ErrorKind) -> bool {
    use cpal::ErrorKind::{DeviceChanged, RealtimeDenied, Xrun};
    !matches!(kind, DeviceChanged | RealtimeDenied | Xrun)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Trois morceaux par phrase ; « lente » attend d'être annulée, « plante » échoue.
    struct Fake;

    impl Synthesis for Fake {
        fn speak(&self, sentence: &Sentence) -> Result<(), String> {
            match sentence.text.as_str() {
                "lente" => {
                    sentence.push(Chunk::Samples(vec![0.1]));
                    while !sentence.cancelled.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
                "plante" => return Err("panne\nde calcul".into()),
                _ => (0..3).for_each(|_| sentence.push(Chunk::Samples(vec![0.5; 4]))),
            }
            Ok(())
        }
    }

    #[derive(Default)]
    struct Recorder(Arc<Mutex<Vec<usize>>>);

    impl Player for Recorder {
        fn feed(&mut self, samples: &[f32]) -> Result<(), String> {
            self.0.lock().unwrap().push(samples.len());
            Ok(())
        }
        fn finish(&mut self) {}
        fn drained(&self, _: Duration) -> bool {
            true
        }
        fn clear(&mut self) {}
    }

    fn run(input: impl BufRead, whole: bool) -> (Vec<Value>, Vec<usize>) {
        let replies = Arc::new(Mutex::new(Vec::new()));
        let fed = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&replies);
        let player = Box::new(Recorder(Arc::clone(&fed)));
        serve(input, Box::new(Fake), player, whole, Arc::new(move |value| seen.lock().unwrap().push(value)));
        let replies = replies.lock().unwrap().clone();
        let fed = fed.lock().unwrap().clone();
        (replies, fed)
    }

    #[test]
    fn sentences_are_said_in_order_and_failures_are_reported() {
        let input = "{\"op\":\"prepare\",\"text\":\"deux\"}\npas du JSON\n{\"op\":\"say\",\"id\":1,\"text\":\"un\"}\n\
                     {\"op\":\"say\",\"id\":2,\"text\":\"deux\"}\n{\"op\":\"say\",\"id\":3,\"text\":\"plante\"}\n{\"op\":\"say\",\"id\":4,\"text\":\" \"}\n";
        let (replies, fed) = run(input.as_bytes(), false);
        assert_eq!(
            replies,
            [json!({"id":1,"ok":true}), json!({"id":2,"ok":true}), json!({"id":3,"error":"panne de calcul"}), json!({"id":4,"ok":true})]
        );
        assert_eq!(fed, [4; 6]);
    }

    #[test]
    fn a_passing_audio_glitch_keeps_the_output_open() {
        use cpal::ErrorKind::*;
        assert!([Xrun, DeviceChanged, RealtimeDenied].into_iter().all(|kind| !closes_output(kind)));
        assert!([DeviceNotAvailable, StreamInvalidated, BackendError].into_iter().all(closes_output));
    }

    #[test]
    fn on_the_processor_a_sentence_is_said_whole() {
        let (_, fed) = run("{\"op\":\"say\",\"id\":1,\"text\":\"un\"}\n".as_bytes(), true);
        assert_eq!(fed, [12]);
    }

    /// Le moteur se charge avec l'application (DLL comprises sous Windows) : seul le modèle manque.
    #[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
    #[test]
    fn the_engine_loads_with_the_application() {
        for cpu_only in [true, false] {
            let error = qwentts_sys::Engine::load(Path::new("absent.gguf"), Path::new("absent.gguf"), cpu_only).err().unwrap();
            assert!(!error.contains("dll") && !error.contains("introuvable") && !error.contains("inattendue"), "{error}");
        }
    }

    /// « stop » coupe la phrase en cours et celles en attente ; la suivante est dite.
    #[test]
    fn stop_cuts_what_is_running_and_waiting() {
        struct Slow(VecDeque<&'static str>);
        impl std::io::Read for Slow {
            fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
                let Some(line) = self.0.pop_front() else { return Ok(0) };
                if line.contains("stop") {
                    std::thread::sleep(Duration::from_millis(150));
                }
                buffer[..line.len()].copy_from_slice(line.as_bytes());
                Ok(line.len())
            }
        }
        let lines = [
            "{\"op\":\"say\",\"id\":1,\"text\":\"lente\"}\n",
            "{\"op\":\"say\",\"id\":2,\"text\":\"un\"}\n",
            "{\"op\":\"stop\"}\n",
            "{\"op\":\"say\",\"id\":3,\"text\":\"trois\"}\n",
        ];
        let (replies, _) = run(std::io::BufReader::new(Slow(lines.into())), false);
        assert_eq!(replies, [json!({"id":1,"interrupted":true}), json!({"id":2,"interrupted":true}), json!({"id":3,"ok":true})]);
    }
}
