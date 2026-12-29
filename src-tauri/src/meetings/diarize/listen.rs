//! Qui parle quand, avec Nemotron-3-Diarization (NVIDIA, licence OpenMDW 1.1), lu par transcribe.cpp.
//!
//! Le modèle suit la réunion au fil du son et garde un numéro par voix (huit au plus par piste). Suivre l’enregistrement
//! ou relire tout le son donne le même résultat : la séparation finale ne recalcule rien de ce qui a été entendu en
//! direct. Mesuré : 6,6 % de parole mal attribuée sur une réunion à trois, contre 21,8 % avec pyannote.
//!
//! Chaque piste s’écoute à part (micro, son du système), ou le son entier pour un import. Le modèle ne reconnaît
//! personne d’une réunion à l’autre : l’empreinte WeSpeaker, prise sur la parole seule de chaque voix, garde ce rôle.
//!
//! Le calcul se fait sur le processeur, dans le processus de séparation : 480 s de son en 14 s avec 4 fils. La carte
//! graphique reste à la transcription.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use serde_json::{json, Value};
use transcribe_cpp::{
    init_backends_with, Backend, BackendMask, DiarizeExtension, DiarizeOptions, DiarizeSessionOptions, Model, ModelOptions, Nemotron3DiarDiarizeOptions,
    Nemotron3DiarPreset,
};

use super::cluster::{self, Source};
use super::{model_error, Ask, MIC, SYSTEM};
use crate::error::{AppError, AppResult};
use crate::meetings::audio_file;
use crate::meetings::providers::{Diarization, Turn};
use crate::model_files::ModelSpec;

pub const VOICES: ModelSpec = ModelSpec {
    repo: "handy-computer/Nemotron-3-Diarization-gguf",
    legacy_dir: "",
    legacy_revision: "dfb4385f5adcd8a108821404b787dbf3835b4590",
    files: &["Nemotron-3-Diarization-Q8_0.gguf"],
};
pub const VOICES_BYTES: u64 = 108_664_384;

const RATE: f64 = 16_000.0;
/// Son écouté par demande : 2 minutes, loin du délai de réponse du processus, même sur un processeur lent.
const SPAN: u64 = 16_000 * 120;
/// Une voix qui parle moins longtemps en tout n’en est pas une.
const MIN_VOICE: f64 = 0.5;
/// Parole prise pour une empreinte : 1 s au moins, 30 s suffisent.
const MIN_PRINT: f64 = 1.0;
const MAX_PRINT: f64 = 30.0;

// ---------------------------------------------------------------------------------------------------------------
// Dans le processus de séparation
// ---------------------------------------------------------------------------------------------------------------

/// Une piste écoutée. Le flux du moteur emprunte sa session : il vit sur son fil, avec son modèle.
struct Listener {
    wav: PathBuf,
    channel: Option<usize>,
    fed: u64,
    sound: mpsc::Sender<Option<Vec<f32>>>,
    heard: mpsc::Receiver<Result<Value, String>>,
}

pub struct Listeners {
    model: PathBuf,
    open: RefCell<Vec<Listener>>,
}

impl Listeners {
    pub fn load(dir: &Path) -> AppResult<Self> {
        init_backends_with(None::<&Path>, BackendMask::for_backend(Backend::Cpu)).map_err(model_error)?;
        let model = dir.join(VOICES.files[0]);
        // Un fichier abîmé se dit au chargement, pas au milieu d’une réunion.
        open_model(&model)?;
        Ok(Self { model, open: RefCell::default() })
    }

    /// `{"wav", "channel", "to", "last"}` : écoute la suite de la piste jusqu’à `to` (échantillons), 2 minutes au plus par
    /// demande. Rend tous les tours depuis le début (`turns` : `[début, fin, voix]` en ms) et où l’écoute en est
    /// (`fed`). Un processus relancé après une panne repart seul du début.
    pub fn listen(&self, args: &Value) -> AppResult<Value> {
        let (wav, channel) = source(args)?;
        let (to, last) = (args["to"].as_u64().unwrap_or(0), args["last"].as_bool().unwrap_or(false));
        let mut open = self.open.borrow_mut();
        let at = match open.iter().position(|listener| listener.wav == wav && listener.channel == channel) {
            Some(at) => at,
            None => {
                open.push(self.start(wav, channel)?);
                open.len() - 1
            }
        };
        let listener = &mut open[at];
        let end = to.min(listener.fed + SPAN);
        let samples = read(&listener.wav, channel, listener.fed, end)?;
        listener.fed = end.max(listener.fed);
        let done = last && listener.fed >= to;
        let fed = listener.fed;
        let mut answer = Err("l’écoute s’est arrêtée".to_string());
        for sound in std::iter::once(Some(samples)).chain(done.then_some(None)) {
            answer = listener.sound.send(sound).ok().and_then(|()| listener.heard.recv().ok()).unwrap_or_else(|| Err("l’écoute s’est arrêtée".into()));
        }
        if done || answer.is_err() {
            open.remove(at);
        }
        let mut answer = answer.map_err(model_error)?;
        answer["fed"] = json!(fed);
        Ok(answer)
    }

    fn start(&self, wav: PathBuf, channel: Option<usize>) -> AppResult<Listener> {
        let (sound, sounds) = mpsc::channel::<Option<Vec<f32>>>();
        let (answers, heard) = mpsc::channel();
        let path = self.model.clone();
        std::thread::Builder::new()
            .name("alfred-voices".into())
            .spawn(move || {
                if let Err(error) = follow(&path, &sounds, &answers) {
                    let _ = answers.send(Err(error));
                }
            })
            .map_err(model_error)?;
        Ok(Listener { wav, channel, fed: 0, sound, heard })
    }
}

fn open_model(path: &Path) -> AppResult<Model> {
    Model::load_with(path, &ModelOptions { backend: Backend::Cpu, ..Default::default() }).map_err(model_error)
}

/// Le fil d’une piste : chaque son reçu donne une réponse ; `None` finit l’écoute.
fn follow(path: &Path, sounds: &mpsc::Receiver<Option<Vec<f32>>>, answers: &mpsc::Sender<Result<Value, String>>) -> Result<(), String> {
    let text = |error: transcribe_cpp::Error| error.to_string();
    let model = open_model(path).map_err(|error| error.message)?;
    let threads = (std::thread::available_parallelism().map_or(4, std::num::NonZeroUsize::get) / 2).clamp(2, 4);
    #[cfg(test)]
    let threads = std::env::var("ALFRED_BANC_FILS").ok().and_then(|n| n.parse().ok()).unwrap_or(threads);
    let mut session = model.diarize_session_with(&DiarizeSessionOptions { n_threads: threads as i32, ..Default::default() }).map_err(text)?;
    let mut preset = Nemotron3DiarDiarizeOptions::default();
    // Le plus précis : il rend les tours par blocs de 27 s.
    preset.preset = Some(Nemotron3DiarPreset::VeryHighLatency);
    let mut options = DiarizeOptions::default();
    options.family = Some(DiarizeExtension::Nemotron3Diar(preset));
    let mut stream = session.stream(&options).map_err(text)?;
    for sound in sounds {
        let last = sound.is_none();
        let update = match sound {
            Some(samples) => stream.feed(&samples),
            None => stream.flush(),
        }
        .map_err(text)?;
        let turns: Vec<Value> = update.segments.iter().map(|turn| json!([turn.t0_ms, turn.t1_ms, turn.speaker_id])).collect();
        if answers.send(Ok(json!({ "turns": turns }))).is_err() || last {
            break;
        }
    }
    Ok(())
}

fn source(args: &Value) -> AppResult<(PathBuf, Option<usize>)> {
    let wav = PathBuf::from(args["wav"].as_str().ok_or_else(|| AppError::new("wav manquant"))?);
    Ok((wav, args["channel"].as_u64().map(|channel| channel as usize)))
}

fn read(wav: &Path, channel: Option<usize>, from: u64, to: u64) -> AppResult<Vec<f32>> {
    match channel {
        Some(channel) => audio_file::read_channel(wav, channel, from, to),
        None => audio_file::read_range(wav, from, to),
    }
    .map_err(model_error)
}

/// `{"wav", "channel", "ranges"}` : le son de ces plages (échantillons), bout à bout, pour l’empreinte d’une voix.
pub fn ranges_of(args: &Value) -> AppResult<Vec<f32>> {
    let (wav, channel) = source(args)?;
    let mut voice = Vec::new();
    for range in args["ranges"].as_array().into_iter().flatten() {
        voice.extend(read(&wav, channel, range[0].as_u64().unwrap_or(0), range[1].as_u64().unwrap_or(0))?);
    }
    Ok(voice)
}

// ---------------------------------------------------------------------------------------------------------------
// Dans Alfred
// ---------------------------------------------------------------------------------------------------------------

struct Track {
    wav: PathBuf,
    channel: Option<usize>,
    source: Source,
    fed: u64,
    /// `(début, fin, voix)`, en secondes, dans l’ordre du temps.
    turns: Vec<(f64, f64, i64)>,
}

/// Une voix d’une piste, et son empreinte avec le temps de parole qui l’a donnée.
struct Voice {
    track: usize,
    id: i64,
    print: Vec<f32>,
    printed: f64,
}

/// L’écoute d’une réunion : en direct (une passe par appel) ou d’un coup.
pub struct Voices {
    ask: Ask,
    /// Le son entier de la réunion.
    wav: PathBuf,
    tracks: Vec<Track>,
    /// Les voix dans l’ordre où elles sont apparues : leur numéro ne change pas pendant la réunion.
    voices: Vec<Voice>,
    pub max_voices: Option<usize>,
}

impl Voices {
    pub fn new(ask: Ask, wav: PathBuf) -> Self {
        Self { ask, wav, tracks: Vec::new(), voices: Vec::new(), max_voices: None }
    }

    pub fn wav(&self) -> &Path {
        &self.wav
    }

    /// Écoute ce qui est écrit et pas encore entendu. Rend `false` s’il n’y a rien de neuf.
    pub fn advance(&mut self, last: bool, progress: &dyn Fn(f32)) -> AppResult<bool> {
        if self.tracks.is_empty() {
            let tracks = super::tracks_of(&self.wav);
            let track = |wav: &Path, channel, source| Track { wav: wav.to_path_buf(), channel, source, fed: 0, turns: Vec::new() };
            self.tracks = if audio_file::track_samples(&tracks) > 0 {
                vec![track(&tracks, Some(MIC), Source::Mic), track(&tracks, Some(SYSTEM), Source::System)]
            } else if audio_file::samples(&self.wav) > 0 {
                vec![track(&self.wav, None, Source::Unknown)]
            } else {
                return Ok(false);
            };
        }
        let (mut news, count) = (false, self.tracks.len());
        for (index, track) in self.tracks.iter_mut().enumerate() {
            let to = if track.channel.is_some() { audio_file::track_samples(&track.wav) } else { audio_file::samples(&track.wav) };
            while track.fed < to || last {
                let reply = (self.ask)(&json!({ "wav": track.wav, "channel": track.channel, "to": to, "last": last }))?;
                track.fed = reply["fed"].as_u64().unwrap_or(to);
                track.turns = turns_of(&reply);
                news = true;
                progress((index as f32 + track.fed as f32 / to.max(1) as f32) / count as f32);
                if track.fed >= to {
                    break;
                }
            }
        }
        Ok(news)
    }

    /// Les tours, les empreintes et la piste de chaque voix.
    pub fn diarization(&mut self) -> AppResult<Diarization> {
        self.meet();
        for at in 0..self.voices.len() {
            self.print(at)?;
        }
        let speech: Vec<f64> = self.voices.iter().map(|voice| speech(&self.tracks[voice.track].turns, voice.id)).collect();
        let mut kept: Vec<usize> = (0..self.voices.len()).filter(|&at| speech[at] >= MIN_VOICE && !self.is_echo(at)).collect();
        // Plus de voix que de participants : la moins présente rejoint celle qui lui ressemble le plus.
        let mut number: Vec<usize> = (0..self.voices.len()).collect();
        if let Some(max) = self.max_voices.filter(|max| kept.len() > *max) {
            kept.retain(|&at| !self.voices[at].print.is_empty());
            let prints: Vec<Vec<f32>> = kept.iter().map(|&at| self.voices[at].print.clone()).collect();
            let seconds: Vec<f32> = kept.iter().map(|&at| speech[at] as f32).collect();
            let sources: Vec<Source> = kept.iter().map(|&at| self.source(at)).collect();
            let mut labels: Vec<usize> = (0..kept.len()).collect();
            cluster::cap_groups(&mut labels, &prints, &seconds, &sources, max.max(1));
            for (i, &at) in kept.iter().enumerate() {
                let group = || (0..kept.len()).filter(|&j| labels[j] == labels[i]);
                number[at] = group().map(|j| kept[j]).max_by(|&a, &b| speech[a].total_cmp(&speech[b])).unwrap_or(at);
            }
        }
        let mut turns: Vec<Turn> = Vec::new();
        for &at in &kept {
            let voice = &self.voices[at];
            turns.extend(self.tracks[voice.track].turns.iter().filter(|turn| turn.2 == voice.id).map(|turn| Turn { start: turn.0, end: turn.1, speaker: number[at] }));
        }
        turns.sort_by(|a, b| a.start.total_cmp(&b.start));
        let shown = |at: usize| kept.contains(&at) && number[at] == at;
        Ok(Diarization {
            turns,
            embeddings: self.voices.iter().enumerate().map(|(at, voice)| if shown(at) { voice.print.clone() } else { Vec::new() }).collect(),
            sources: (0..self.voices.len()).map(|at| self.source(at)).collect(),
        })
    }

    fn source(&self, at: usize) -> Source {
        self.tracks[self.voices[at].track].source
    }

    /// Donne un numéro aux voix nouvelles, dans l’ordre où elles prennent la parole.
    fn meet(&mut self) {
        let mut found: Vec<(f64, usize, i64)> = Vec::new();
        for (track, heard) in self.tracks.iter().enumerate() {
            for &(start, _, id) in &heard.turns {
                let known = self.voices.iter().any(|voice| (voice.track, voice.id) == (track, id)) || found.iter().any(|(_, t, i)| (*t, *i) == (track, id));
                if !known {
                    found.push((start, track, id));
                }
            }
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.voices.extend(found.into_iter().map(|(_, track, id)| Voice { track, id, print: Vec::new(), printed: 0.0 }));
    }

    /// L’empreinte d’une voix, sur ses plus longs moments où elle parle seule. Refaite quand elle a parlé moitié plus.
    fn print(&mut self, at: usize) -> AppResult<()> {
        let track = &self.tracks[self.voices[at].track];
        let mut alone = alone(&track.turns, self.voices[at].id);
        alone.sort_by(|a, b| (b.1 - b.0).total_cmp(&(a.1 - a.0)));
        let mut taken = 0.0;
        let ranges: Vec<[u64; 2]> = alone
            .iter()
            .map_while(|&(start, end)| {
                let length = (end - start).min(MAX_PRINT - taken);
                taken += length;
                (length > 0.1).then(|| [(start * RATE) as u64, ((start + length) * RATE) as u64])
            })
            .collect();
        if taken < MIN_PRINT || taken < self.voices[at].printed * 1.5 {
            return Ok(());
        }
        let reply = (self.ask)(&json!({ "wav": track.wav, "channel": track.channel, "ranges": ranges }))?;
        let mut print: Vec<f32> = reply["embedding"].as_array().into_iter().flatten().map(|value| value.as_f64().unwrap_or(0.0) as f32).collect();
        cluster::normalize(&mut print);
        self.voices[at].print = print;
        self.voices[at].printed = taken;
        Ok(())
    }

    /// Une voix du micro qui parle surtout pendant la visio et ressemble à une de ses voix n’est que son écho : une
    /// réunion d’avant l’annulation, ou un reste.
    fn is_echo(&self, at: usize) -> bool {
        let voice = &self.voices[at];
        if self.source(at) != Source::Mic || voice.print.is_empty() {
            return false;
        }
        let similar = self
            .voices
            .iter()
            .enumerate()
            .any(|(other, far)| self.source(other) == Source::System && !far.print.is_empty() && cluster::cosine(&voice.print, &far.print) >= cluster::ECHO_SIMILAR);
        let call: Vec<(f64, f64)> = self.tracks.iter().filter(|track| track.source == Source::System).flat_map(|track| &track.turns).map(|turn| (turn.0, turn.1 + cluster::ECHO_DELAY)).collect();
        let mine: Vec<(f64, f64)> = self.tracks[voice.track].turns.iter().filter(|turn| turn.2 == voice.id).map(|turn| (turn.0, turn.1)).collect();
        let total: f64 = mine.iter().map(|(a, b)| b - a).sum();
        similar && total - length_outside(&mine, &call) > total * f64::from(cluster::ECHO_OVERLAP)
    }

    /// Une ligne pour le journal de la réunion.
    pub fn describe(&self) -> String {
        let voices: Vec<String> = self
            .voices
            .iter()
            .enumerate()
            .map(|(at, voice)| {
                let echo = if self.is_echo(at) { ", écho de la visio" } else { "" };
                format!("voix {} : {:.1} s, {}, empreinte sur {:.1} s{echo}", at + 1, speech(&self.tracks[voice.track].turns, voice.id), self.source(at).label(), voice.printed)
            })
            .collect();
        let prints: Vec<Vec<f32>> = self.voices.iter().map(|voice| voice.print.clone()).collect();
        format!("{} (participants : {}). Similarité des empreintes : {}", voices.join(" ; "), self.max_voices.map_or("inconnu".into(), |max| max.to_string()), super::similarities(&prints))
    }
}

fn turns_of(reply: &Value) -> Vec<(f64, f64, i64)> {
    let mut turns: Vec<(f64, f64, i64)> = reply["turns"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|turn| (turn[0].as_f64().unwrap_or(0.0) / 1_000.0, turn[1].as_f64().unwrap_or(0.0) / 1_000.0, turn[2].as_i64().unwrap_or(0)))
        .collect();
    turns.sort_by(|a, b| a.0.total_cmp(&b.0));
    turns
}

fn speech(turns: &[(f64, f64, i64)], id: i64) -> f64 {
    turns.iter().filter(|turn| turn.2 == id).map(|turn| turn.1 - turn.0).sum()
}

/// Ce qui reste de `spans` une fois `others` retirés.
fn outside(spans: &[(f64, f64)], others: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut others = others.to_vec();
    others.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::new();
    for &(start, end) in spans {
        let mut from = start;
        for &(a, b) in others.iter().filter(|(a, b)| *a < end && *b > start) {
            if a > from {
                out.push((from, a));
            }
            from = from.max(b);
        }
        if from < end {
            out.push((from, end));
        }
    }
    out
}

fn length_outside(spans: &[(f64, f64)], others: &[(f64, f64)]) -> f64 {
    outside(spans, others).iter().map(|(a, b)| b - a).sum()
}

/// Les moments où une voix parle seule sur sa piste.
fn alone(turns: &[(f64, f64, i64)], id: i64) -> Vec<(f64, f64)> {
    let (mine, others): (Vec<_>, Vec<_>) = turns.iter().partition(|turn| turn.2 == id);
    let spans = |turns: Vec<&(f64, f64, i64)>| turns.into_iter().map(|turn| (turn.0, turn.1)).collect::<Vec<_>>();
    outside(&spans(mine), &spans(others))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn recording(dir: &Path, seconds: u32, tracks: bool) -> PathBuf {
        for (name, channels) in [("audio.wav", 1), ("tracks.wav", 2)] {
            if channels == 1 || tracks {
                let mut wav = audio_file::create(&dir.join(name), channels).unwrap();
                (0..seconds * 16_000 * u32::from(channels)).for_each(|_| wav.write_sample(100i16).unwrap());
                wav.finalize().unwrap();
            }
        }
        dir.join("audio.wav")
    }

    /// Un faux processus : les tours de chaque piste (ms), et l’empreinte selon l’instant du premier morceau lu.
    fn asking(turns: impl Fn(Option<u64>) -> Value + Send + 'static, print: impl Fn(Option<u64>, u64) -> [f32; 2] + Send + 'static) -> (Ask, Arc<Mutex<Vec<Value>>>) {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        let ask = move |args: &Value| {
            seen.lock().unwrap().push(args.clone());
            let channel = args["channel"].as_u64();
            Ok(if args["ranges"].is_array() { json!({ "embedding": print(channel, args["ranges"][0][0].as_u64().unwrap() / 16_000) }) } else { json!({ "turns": turns(channel), "fed": args["to"] }) })
        };
        (Box::new(ask), asked)
    }

    /// Deux personnes dans la visio, l’utilisateur, et un reste d’écho au micro : trois voix, chacune sur sa piste.
    #[test]
    fn each_track_gives_its_voices_and_the_echo_is_not_one() {
        let dir = tempfile::tempdir().unwrap();
        let turns = |channel| if channel == Some(1) { json!([[0, 8_000, 0], [10_000, 18_000, 1]]) } else { json!([[20_000, 28_000, 0], [100, 7_900, 1]]) };
        let print = |channel, second| match (channel, second) {
            (Some(1), 0) | (Some(0), 0) => [1.0, 0.0],
            (Some(1), _) => [0.0, 1.0],
            _ => [0.7, -0.7],
        };
        let mut voices = Voices::new(asking(turns, print).0, recording(dir.path(), 30, true));
        assert!(voices.advance(true, &|_| {}).unwrap());
        let found = voices.diarization().unwrap();
        let said: Vec<(f64, Source)> = found.turns.iter().map(|turn| (turn.start, found.sources[turn.speaker])).collect();
        assert_eq!(said, [(0.0, Source::System), (10.0, Source::System), (20.0, Source::Mic)]);
        assert!(voices.describe().contains("écho de la visio"), "{}", voices.describe());
        // Deux participants : les deux voix de la visio se rejoignent, jamais avec le micro.
        voices.max_voices = Some(2);
        let capped = voices.diarization().unwrap();
        let speakers: Vec<usize> = capped.turns.iter().map(|turn| turn.speaker).collect();
        assert_eq!(speakers[0], speakers[1]);
        assert_ne!(speakers[0], speakers[2]);
    }

    /// En direct : les numéros ne changent pas quand une voix arrive, et seule la suite du son est demandée.
    #[test]
    fn a_voice_keeps_its_number_while_the_meeting_goes_on() {
        let dir = tempfile::tempdir().unwrap();
        let wav = recording(dir.path(), 20, false);
        let count = Arc::new(Mutex::new(1));
        let shown = count.clone();
        let turns = move |_| if *shown.lock().unwrap() == 1 { json!([[5_000, 9_000, 3]]) } else { json!([[5_000, 9_000, 3], [1_000, 3_000, 0]]) };
        let (ask, asked) = asking(turns, |_, second| if second == 5 { [1.0, 0.0] } else { [0.0, 1.0] });
        let mut voices = Voices::new(ask, wav.clone());
        assert!(voices.advance(false, &|_| {}).unwrap());
        assert_eq!(voices.diarization().unwrap().turns[0].speaker, 0);
        assert!(!voices.advance(false, &|_| {}).unwrap(), "rien de neuf");
        *count.lock().unwrap() = 2;
        assert!(voices.advance(true, &|_| {}).unwrap());
        let found = voices.diarization().unwrap();
        assert_eq!(found.turns.iter().map(|turn| turn.speaker).collect::<Vec<_>>(), [1, 0]);
        assert_eq!(found.embeddings, [[1.0, 0.0], [0.0, 1.0]]);
        let prints = asked.lock().unwrap().iter().filter(|args| args["ranges"].is_array()).count();
        assert_eq!(prints, 2, "une empreinte par voix, pas une par passe");
    }

    #[test]
    fn speech_alone_leaves_out_every_overlap() {
        let turns = [(0.0, 10.0, 1), (2.0, 3.0, 2), (5.0, 12.0, 3)];
        assert_eq!(alone(&turns, 1), [(0.0, 2.0), (3.0, 5.0)]);
        assert_eq!(alone(&turns, 3), [(10.0, 12.0)]);
        assert_eq!(length_outside(&[(0.0, 4.0)], &[(1.0, 2.0), (1.5, 3.0)]), 2.0);
    }

    /// Sur le vrai modèle, avec de vrais sons : `ALFRED_DIAR_WAV=<audio.wav, tracks.wav à côté> cargo test --lib
    /// listen_to_a_real_recording -- --ignored --nocapture`. Rend les tours et les empreintes en JSON ;
    /// `ALFRED_DIAR_OLD=1` : avec la méthode d’avant, pour comparer.
    #[test]
    #[ignore = "mesure : lit les modèles du cache de Hugging Face"]
    fn listen_to_a_real_recording() {
        let wav = PathBuf::from(std::env::var("ALFRED_DIAR_WAV").expect("ALFRED_DIAR_WAV"));
        let started = std::time::Instant::now();
        let found = if std::env::var("ALFRED_DIAR_OLD").is_ok() {
            super::super::diarize_with_hub_models(&[wav]).remove(0).0
        } else {
            let cache = crate::model_files::hub_cache();
            let installed = |spec: &ModelSpec| spec.installed_in(Path::new("/nonexistent"), &cache).expect("modèle dans le cache").dir;
            let voices = std::env::var("ALFRED_DIAR_MODEL").map_or_else(|_| installed(&VOICES), PathBuf::from);
            let models = super::super::load_voices(&voices, &installed(&super::super::EMBEDDING)).unwrap();
            let mut voices = Voices::new(Box::new(move |args| models.answer(args)), wav);
            voices.advance(true, &|_| {}).unwrap();
            let found = voices.diarization().unwrap();
            eprintln!("{}", voices.describe());
            found
        };
        eprintln!("{:.1} s de calcul", started.elapsed().as_secs_f64());
        let turns: Vec<Value> = found.turns.iter().map(|turn| json!([turn.start, turn.end, turn.speaker])).collect();
        println!("{}", json!({ "turns": turns, "embeddings": found.embeddings }));
    }
}
