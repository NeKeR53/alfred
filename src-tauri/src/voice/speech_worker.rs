//! Le processus de la voix d'Alfred : l'exécutable relancé avec [`WORKER_FLAG`], qui garde Qwen3-TTS et la voix clonée
//! chargés (crate `qwentts-sys`), calcule les phrases et les joue. Une panne du pilote graphique ne fait tomber que lui.
//!
//! Lignes JSON sur l'entrée :
//! - `{"op": "prepare", "text": "…"}` : calcule la phrase d'avance, sans la dire (aucune réponse) ;
//! - `{"op": "say", "id": 3, "text": "…"}` : dit la phrase, calculée d'avance si elle a été préparée ;
//! - `voice`, facultatif sur « prepare » et « say » : `{"reference": "…", "text": "…"}`, la voix de cette phrase
//!   (AP-169). Absent : la voix du démarrage. Les voix clonées restent en mémoire, quatre au plus ;
//! - `{"op": "stop"}` : coupe la phrase en cours, oublie celles en attente et ce qui a été préparé ;
//! - `{"op": "route", "also": "BlackHole 2ch"}` : les phrases suivantes sont jouées aussi sur cette sortie (le micro
//!   de réunion, AP-13), en plus de la sortie par défaut ; `"also": null` revient à la seule sortie par défaut.
//!
//! Une phrase dite avec sa propre voix ajoute `"voice": true` à sa réponse ; `"warning": "…"` : sa voix n'a pas pu servir,
//! celle du démarrage a parlé. Chaque « say » reçoit une ligne : `{"id": 3, "ok": true}`, `{"id": 3, "interrupted": true}` ou
//! `{"id": 3, "error": "…"}`. Une seconde sortie qui ne s'ouvre pas ou se perd rend l'erreur de la phrase : la voix
//! n'est pas entrée dans la réunion. `{"ready": true}` (ou `{"ready": false, "error": "…"}`) annonce que le modèle est chargé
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
use super::tts::VoiceRef;

/// Premier argument ; suivent le modèle, son codec, l'enregistrement, son texte, la langue, puis `gpu` ou `cpu`.
pub const WORKER_FLAG: &str = "--speech-worker";
/// Sans nouveau morceau pendant ce temps, le calcul est tenu pour bloqué.
const STALL: Duration = Duration::from_secs(60);

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Command {
    Prepare {
        text: String,
        #[serde(default)]
        voice: Option<VoiceRef>,
    },
    Say {
        id: u64,
        text: String,
        #[serde(default)]
        voice: Option<VoiceRef>,
    },
    Stop,
    Route { also: Option<String> },
}

enum Chunk {
    Samples(Vec<f32>),
    End,
    Failed(String),
}

/// Une phrase : son texte, et son audio au fil du calcul.
struct Sentence {
    text: String,
    voice: Option<VoiceRef>,
    /// Sa voix n’a pas pu servir : pourquoi.
    warning: Mutex<Option<String>>,
    sender: mpsc::Sender<Chunk>,
    receiver: Mutex<mpsc::Receiver<Chunk>>,
    cancelled: AtomicBool,
}

impl Sentence {
    fn new(text: &str, voice: Option<VoiceRef>) -> Arc<Self> {
        let (sender, receiver) = mpsc::channel();
        Arc::new(Self { text: text.into(), voice, warning: Mutex::new(None), sender, receiver: Mutex::new(receiver), cancelled: AtomicBool::new(false) })
    }

    fn push(&self, chunk: Chunk) {
        let _ = self.sender.send(chunk);
    }
}

/// Les voix clonées gardées en mémoire ; au-delà, la moins récemment dite sort.
const KEPT_VOICES: usize = 4;

struct Cloned<V> {
    kept: VecDeque<(VoiceRef, V)>,
}

impl<V> Default for Cloned<V> {
    fn default() -> Self {
        Self { kept: VecDeque::new() }
    }
}

impl<V> Cloned<V> {
    /// La voix de cette phrase : celle du démarrage, ou la sienne, clonée une fois. Une voix qui échoue laisse la
    /// phrase à celle du démarrage, et dit pourquoi.
    fn voice_of<'a>(&'a mut self, start: &'a V, sentence: &Sentence, clone: impl FnOnce(&VoiceRef) -> Result<V, String>) -> &'a V {
        let Some(wanted) = &sentence.voice else { return start };
        match self.kept.iter().position(|(known, _)| known == wanted) {
            Some(at) => {
                if let Some(found) = self.kept.remove(at) {
                    self.kept.push_back(found);
                }
            }
            None => match clone(wanted) {
                Ok(voice) => {
                    if self.kept.len() == KEPT_VOICES {
                        self.kept.pop_front();
                    }
                    self.kept.push_back((wanted.clone(), voice));
                }
                Err(error) => {
                    if let Ok(mut warning) = sentence.warning.lock() {
                        *warning = Some(crate::kernel::i18n::fr(format!("voix non imitée ({error}), la voix de départ parle")));
                    }
                    return start;
                }
            },
        }
        self.kept.back().map_or(start, |(_, voice)| voice)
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
    /// Sortie à ajouter à la sortie par défaut pour les phrases suivantes (AP-13) ; `None` : la seule sortie par défaut.
    fn route(&mut self, _also: Option<&str>) {}
    /// Pourquoi la sortie ajoutée n'a pas joué la dernière phrase.
    fn take_route_error(&mut self) -> Option<String> {
        None
    }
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
        cloned: Mutex<Cloned<qwentts_sys::Voice>>,
    }
    impl Synthesis for Qwen {
        fn speak(&self, sentence: &Sentence) -> Result<(), String> {
            let mut cloned = self.cloned.lock().map_err(|_| crate::kernel::i18n::fr("synthèse interrompue").to_string())?;
            let voice = cloned.voice_of(&self.voice, sentence, |wanted| {
                let samples = super::resample::read_wav(&wanted.reference, qwentts_sys::RATE)?;
                self.engine.clone_voice(&samples, &wanted.text)
            });
            self.engine
                .speak(
                    voice,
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
    let qwen = Qwen { engine, voice, language, cloned: Mutex::default() };
    // Préchauffage : la première génération compile le calcul de la carte graphique.
    qwen.speak(&Sentence::new("Bonjour.", None))?;
    Ok(Box::new(qwen))
}

#[cfg(not(any(target_os = "macos", all(windows, target_arch = "x86_64"))))]
fn load(_: &Path, _: &Path, _: &Path, _: &str, _: String, _: bool) -> Result<Box<dyn Synthesis + Send>, String> {
    Err(crate::kernel::i18n::fr("la voix d'Alfred n'existe pas pour cet ordinateur").into())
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
    // Sortie ajoutée (AP-13) : chaque phrase part avec la route en vigueur quand elle est demandée.
    let mut route: Option<String> = None;
    let (to_generate, generating) = mpsc::channel::<Arc<Sentence>>();
    let (to_say, saying) = mpsc::channel::<(u64, u64, Arc<Sentence>, Option<String>)>();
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
        for (id, said_in, sentence, also) in saying {
            let cut = || current.load(Ordering::SeqCst) != said_in;
            player.route(also.as_deref());
            let said = say(&sentence, player.as_mut(), whole, &cut);
            let said = match (said, player.take_route_error()) {
                (Ok(_), Some(error)) => Err(error),
                (said, _) => said,
            };
            let mut answer = match said {
                Ok(true) => json!({ "id": id, "ok": true }),
                Ok(false) => json!({ "id": id, "interrupted": true }),
                Err(error) => json!({ "id": id, "error": error.replace('\n', " ") }),
            };
            if let Some(warning) = sentence.warning.lock().ok().and_then(|mut warning| warning.take()) {
                answer["warning"] = json!(warning);
            } else if sentence.voice.is_some() {
                answer["voice"] = json!(true);
            }
            reply(answer);
        }
    });
    let mut prepared: HashMap<(String, Option<VoiceRef>), Arc<Sentence>> = HashMap::new();
    // Phrases demandées : un « stop » arrête leur calcul.
    let mut live: VecDeque<Arc<Sentence>> = VecDeque::new();
    for line in input.lines().map_while(Result::ok) {
        let Ok(command) = serde_json::from_str::<Command>(&line) else { continue };
        match command {
            Command::Prepare { text, voice } => {
                let key = (text.trim().to_string(), voice);
                if !key.0.is_empty() && !prepared.contains_key(&key) {
                    let sentence = Sentence::new(&key.0, key.1.clone());
                    prepared.insert(key, Arc::clone(&sentence));
                    let _ = to_generate.send(sentence);
                }
            }
            Command::Say { id, text, voice } => {
                // Calculée d’avance, avec la même voix seulement.
                let key = (text.trim().to_string(), voice);
                let sentence = prepared.remove(&key).unwrap_or_else(|| {
                    let sentence = Sentence::new(&key.0, key.1.clone());
                    let _ = to_generate.send(Arc::clone(&sentence));
                    sentence
                });
                live.retain(|sentence| Arc::strong_count(sentence) > 1);
                live.push_back(Arc::clone(&sentence));
                let _ = to_say.send((id, epoch.load(Ordering::SeqCst), sentence, route.clone()));
            }
            Command::Route { also } => {
                route = also.map(|name| name.trim().to_string()).filter(|name| !name.is_empty());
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
    let receiver = sentence.receiver.lock().map_err(|_| crate::kernel::i18n::fr("synthèse interrompue").to_string())?;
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
                    return Err(crate::kernel::i18n::fr("la synthèse ne répond plus").into());
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(crate::kernel::i18n::fr("synthèse interrompue").into()),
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

/// La sortie par défaut du système, ouverte à la première phrase ; et la sortie ajoutée (micro de réunion, AP-13).
#[derive(Default)]
pub(super) struct Speakers {
    output: Option<Output>,
    /// Nom de la sortie ajoutée, et la sortie une fois ouverte.
    also: Option<(String, Option<Output>)>,
    /// La sortie ajoutée n'a pas joué : pourquoi.
    also_error: Option<String>,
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
            self.output = Some(Output::open(None, VOICE_RATE)?);
        }
        self.output.as_mut().ok_or_else(|| crate::kernel::i18n::fr("aucun haut-parleur").into())
    }

    /// La sortie ajoutée, ouverte au besoin ; une panne est gardée pour la phrase, sans arrêter la sortie par défaut.
    fn also_output(&mut self) -> Option<&mut Output> {
        if self.also_error.is_some() {
            return None;
        }
        let (name, output) = self.also.as_mut()?;
        if output.as_ref().is_some_and(|output| output.queue.lost.load(Ordering::SeqCst)) {
            *output = None;
            self.also_error = Some(crate::kernel::i18n::fr(format!("la sortie « {name} » s'est arrêtée")));
            return None;
        }
        if output.is_none() {
            match Output::open(Some(name.as_str()), VOICE_RATE) {
                Ok(opened) => *output = Some(opened),
                Err(error) => {
                    self.also_error = Some(error);
                    return None;
                }
            }
        }
        output.as_mut()
    }
}

fn push(output: &mut Output, samples: &[f32]) {
    let mut converted = Vec::new();
    output.upsampler.process(samples, &mut converted);
    if let Ok(mut queue) = output.queue.samples.lock() {
        queue.extend(converted);
    }
}

fn finish_output(output: &mut Output) {
    let mut rest = Vec::new();
    output.upsampler.finish(&mut rest);
    if let Ok(mut queue) = output.queue.samples.lock() {
        queue.extend(rest);
    }
}

fn clear_output(output: &mut Output) {
    output.upsampler.reset();
    if let Ok(mut queue) = output.queue.samples.lock() {
        queue.clear();
    }
}

impl Player for Speakers {
    fn feed(&mut self, samples: &[f32]) -> Result<(), String> {
        push(self.output()?, samples);
        if let Some(also) = self.also_output() {
            push(also, samples);
        }
        Ok(())
    }

    fn finish(&mut self) {
        if let Some(output) = &mut self.output {
            finish_output(output);
        }
        if let Some((_, Some(output))) = &mut self.also {
            finish_output(output);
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
            clear_output(output);
        }
        if let Some((_, Some(output))) = &mut self.also {
            clear_output(output);
        }
    }

    fn route(&mut self, also: Option<&str>) {
        self.also_error = None;
        match also {
            None => self.also = None,
            Some(name) if self.also.as_ref().is_some_and(|(current, _)| current == name) => {}
            Some(name) => self.also = Some((name.to_string(), None)),
        }
    }

    fn take_route_error(&mut self) -> Option<String> {
        self.also_error.take()
    }
}

impl Output {
    /// Ouvre la sortie par défaut (`None`) ou celle de ce nom, pour un son à `from` échantillons par seconde.
    fn open(device: Option<&str>, from: u32) -> Result<Self, String> {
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
            Err(error) => {
                let _ = ready.send(Err(error));
            }
        });
        let rate = opened.recv_timeout(Duration::from_secs(10)).map_err(|_| crate::kernel::i18n::fr("le haut-parleur ne répond pas").to_string())??;
        Ok(Self { queue, upsampler: Upsampler::new(from, rate), _stop: stop })
    }
}

/// Taux de la voix d’Alfred.
const VOICE_RATE: u32 = 24_000;

/// Joue un court extrait sur la sortie par défaut et attend sa fin, ou `stop`.
pub(super) fn play_clip(samples: &[f32], rate: u32, stop: &std::sync::atomic::AtomicBool) -> Result<(), String> {
    let mut output = Output::open(None, rate)?;
    push(&mut output, samples);
    finish_output(&mut output);
    let longest = Duration::from_millis(samples.len() as u64 * 1_000 / u64::from(rate.max(1)) + 3_000);
    let started = std::time::Instant::now();
    while started.elapsed() < longest && !stop.load(Ordering::SeqCst) && !output.queue.lost.load(Ordering::SeqCst) {
        if output.queue.samples.lock().map_or(true, |queue| queue.is_empty()) {
            // Ce que le système a déjà pris se fait encore entendre.
            std::thread::sleep(Duration::from_millis(150));
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

/// Ouvre la sortie à son taux natif : la voix y est convertie ici, avec soin ; la conversion au vol du système laisse
/// des aigus parasites, un grésillement.
fn open_stream(queue: Arc<Queue>, name: Option<&str>) -> Result<(cpal::Stream, u32), String> {
    use cpal::SampleFormat;
    let failed = |error: cpal::Error| format!("haut-parleur indisponible : {error}");
    let device = match name {
        None => cpal::default_host().default_output_device().ok_or(crate::kernel::i18n::fr("aucun haut-parleur"))?,
        Some(name) => super::meeting_mic::output_device(name)
            .ok_or_else(|| crate::kernel::i18n::fr(format!("la sortie « {name} » est introuvable")))?,
    };
    let supported = device.default_output_config().map_err(failed)?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let stream = match format {
        SampleFormat::F32 => build::<f32>(&device, &config, queue),
        SampleFormat::I16 => build::<i16>(&device, &config, queue),
        SampleFormat::I32 => build::<i32>(&device, &config, queue),
        SampleFormat::U16 => build::<u16>(&device, &config, queue),
        other => return Err(crate::kernel::i18n::fr(format!("format de haut-parleur non géré : {other}"))),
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
            log::warn!("haut-parleur : {error}");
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

    /// AP-13 : la sortie ajoutée suit `route` ; une sortie ajoutée en panne rend l'erreur de la phrase.
    #[test]
    fn a_route_adds_an_output_and_its_failure_fails_the_sentence() {
        #[derive(Default)]
        struct Routed {
            routes: Arc<Mutex<Vec<Option<String>>>>,
            failing: bool,
            pending: Option<String>,
        }
        impl Player for Routed {
            fn feed(&mut self, _: &[f32]) -> Result<(), String> {
                Ok(())
            }
            fn finish(&mut self) {}
            fn drained(&self, _: Duration) -> bool {
                true
            }
            fn clear(&mut self) {}
            fn route(&mut self, also: Option<&str>) {
                self.routes.lock().unwrap().push(also.map(str::to_string));
                self.pending = also.filter(|_| self.failing).map(|name| format!("la sortie « {name} » est introuvable"));
            }
            fn take_route_error(&mut self) -> Option<String> {
                self.pending.take()
            }
        }
        let input = "{\"op\":\"say\",\"id\":1,\"text\":\"un\"}\n{\"op\":\"route\",\"also\":\"BlackHole 2ch\"}\n\
                     {\"op\":\"say\",\"id\":2,\"text\":\"deux\"}\n{\"op\":\"route\",\"also\":null}\n{\"op\":\"say\",\"id\":3,\"text\":\"trois\"}\n";
        let replies = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&replies);
        let routes = Arc::new(Mutex::new(Vec::new()));
        let player = Box::new(Routed { routes: Arc::clone(&routes), failing: true, pending: None });
        serve(input.as_bytes(), Box::new(Fake), player, false, Arc::new(move |value| seen.lock().unwrap().push(value)));
        assert_eq!(*routes.lock().unwrap(), [None, Some("BlackHole 2ch".to_string()), None]);
        assert_eq!(
            *replies.lock().unwrap(),
            [json!({"id":1,"ok":true}), json!({"id":2,"error":"la sortie « BlackHole 2ch » est introuvable"}), json!({"id":3,"ok":true})]
        );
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

    /// AP-169 : la voix d’une phrase, clonée une fois ; quatre au plus ; un échec laisse celle du démarrage.
    #[test]
    fn each_sentence_takes_its_voice_and_falls_back_to_the_first_one() {
        fn voice(name: &str) -> Option<VoiceRef> {
            Some(VoiceRef { reference: name.into(), text: "Bonjour.".into(), made: 0 })
        }
        let mut cloned: Cloned<String> = Cloned::default();
        let start = "départ".to_string();
        let mut clones = 0;
        let mut said = |wanted: Option<VoiceRef>| {
            let sentence = Sentence::new("un", wanted);
            let voice = cloned
                .voice_of(&start, &sentence, |wanted| {
                    clones += 1;
                    let name = wanted.reference.display().to_string();
                    if name == "cassée" { Err("illisible".into()) } else { Ok(name) }
                })
                .clone();
            let warned = sentence.warning.lock().unwrap().is_some();
            (voice, warned, clones)
        };
        assert_eq!(said(voice("a")), ("a".into(), false, 1));
        assert_eq!(said(None), ("départ".into(), false, 1));
        assert_eq!(said(voice("a")), ("a".into(), false, 1));
        assert_eq!(said(voice("cassée")), ("départ".into(), true, 2));
        for (name, count) in [("b", 3), ("c", 4), ("d", 5), ("e", 6)] {
            assert_eq!(said(voice(name)), (name.into(), false, count));
        }
        // « a », la moins récemment dite, est sortie.
        assert_eq!(said(voice("a")), ("a".into(), false, 7));
        // Refaite au même endroit, avec le même texte : elle est imitée à nouveau.
        assert_eq!(said(voice("a").map(|voice| VoiceRef { made: 1, ..voice })), ("a".into(), false, 8));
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
