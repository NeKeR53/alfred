//! Banc d’AP-186 : rejoue la chaîne du produit sur un son, sans micro ni application, et écrit en JSON ce que rend chaque
//! marche (tours bruts du modèle, tours après [`listen::Voices::diarization`], passages découpés, attribution, personnes
//! gardées, texte). Les mêmes fonctions et les mêmes réglages qu’Alfred : l’enregistreur (écho, mélange, découpe), la
//! transcription dans son processus, la séparation, la recoupe, l’attribution et les personnes.
//!
//! `ALFRED_BANC_JOB=<travaux.json> ALFRED_BANC_EXE=<exécutable alfred construit> cargo test --lib banc_du_corpus --
//! --ignored --nocapture`. Le fichier des travaux est une liste :
//! `{"dir", "out", "mode": "enregistrement" | "pistes" | "import", "engine": "nemotron" | "avant", "kind": "reunion" |
//! "conversation", "turns": <tours à la place du modèle>, "direct": bool, "prints": bool, "voices": <base de voix gardées>,
//! "onlyVoices": bool, "beforeNoiseRule": bool}`.
//!
//! `dir` porte `audio.wav`, et `tracks.wav` pour deux pistes (micro, son du système). `enregistrement` : sons bruts, avec
//! annulation de l’écho ; `pistes` : sons déjà nettoyés par un enregistrement ; `import` : un seul son. La sortie contient
//! du texte et des empreintes : sur de vrais enregistrements, elle reste dans un dossier privé.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde_json::{json, Value};
use tokio::sync::mpsc;

use super::listen::{Voices, VOICES};
use super::{all_windows, assign_sources, load, load_voices, separate, tracks_of, Models, Voiced, EMBEDDING, FRAME_SAMPLES, MIC, SEGMENTATION, STEP, SYSTEM, WINDOW};
use crate::meetings::alfred;
use crate::meetings::items::Item;
use crate::meetings::chunker::{Chunker, Cutting};
use crate::meetings::cutter::Cutter;
use crate::meetings::diarize::{Diarization, Turn};
use crate::meetings::speakers::Names;
use crate::meetings::{self, audio_file, capture, adapters::store};
use crate::ai::model_files::ModelSpec;
use crate::kernel::state::AppState;
use crate::voice::stt::Transcriber;

const RATE: u64 = 16_000;
/// Le direct lit la suite du son à ce rythme (`LIVE_EVERY`).
const EVERY: u64 = 15;

/// Les modèles d’un seul fil de l’essai.
struct Shared<T>(Rc<T>);

// SAFETY : créés et lus par le seul fil de l’essai.
unsafe impl<T> Send for Shared<T> {}

#[derive(Default)]
struct Engines {
    nemotron: Option<Rc<Voiced>>,
    windows: Option<Rc<Models>>,
}

fn installed(spec: &ModelSpec) -> PathBuf {
    spec.installed_in(Path::new("/nonexistent"), &crate::ai::model_files::hub_cache()).expect("modèle dans le cache").dir
}

impl Engines {
    fn nemotron(&mut self) -> Rc<Voiced> {
        self.nemotron.get_or_insert_with(|| Rc::new(load_voices(&installed(&VOICES), &installed(&EMBEDDING)).unwrap())).clone()
    }

    fn windows(&mut self) -> Rc<Models> {
        self.windows.get_or_insert_with(|| Rc::new(load(&installed(&SEGMENTATION), &installed(&EMBEDDING)).unwrap())).clone()
    }
}

/// Les tours bruts rendus par le modèle, par piste (`mono`, `0`, `1`) : ceux de la dernière réponse.
type Raw = Arc<Mutex<BTreeMap<String, Value>>>;

fn key(args: &Value) -> String {
    args["channel"].as_u64().map_or_else(|| "mono".into(), |channel| channel.to_string())
}

/// La séparation du produit. `injected` : des tours venus d’un fichier à la place de ceux du modèle (référence, autre
/// modèle) ; les empreintes restent calculées par Alfred.
fn voices(models: Rc<Voiced>, wav: PathBuf, injected: Option<Value>, raw: Raw) -> Voices {
    let models = Shared(models);
    Voices::new(
        Box::new(move |args: &Value| {
            let models = &models;
            if args["ranges"].is_array() {
                return models.0.answer(args);
            }
            let reply = match &injected {
                Some(turns) => {
                    let until = args["to"].as_u64().unwrap_or(0) * 1_000 / RATE;
                    let heard: Vec<&Value> = turns[key(args)].as_array().into_iter().flatten().filter(|turn| turn[0].as_u64().unwrap_or(0) < until).collect();
                    json!({ "turns": heard, "fed": args["to"] })
                }
                None => models.0.answer(args)?,
            };
            raw.lock().unwrap().insert(key(args), reply["turns"].clone());
            Ok(reply)
        }),
        wav,
    )
}

fn turns_json(turns: &[Turn]) -> Value {
    turns.iter().map(|turn| json!([turn.start, turn.end, turn.speaker])).collect()
}

fn diarization_json(diarization: &Diarization) -> Value {
    json!({
        "turns": turns_json(&diarization.turns),
        "sources": diarization.sources.iter().map(|source| source.label()).collect::<Vec<_>>(),
        "embeddings": diarization.embeddings,
    })
}

/// Les passages tels que la base les garde : `[numéro, début, fin, piste, voix, texte]`.
fn passages(state: &AppState, id: &str) -> Value {
    let db = state.app_db.lock().unwrap();
    let segments = store::segments(&db, id).unwrap();
    let spans = store::segment_spans(&db, id).unwrap();
    let words = store::segment_words(&db, id).unwrap();
    segments
        .iter()
        .map(|segment| {
            let idx = segment["idx"].as_i64().unwrap();
            let span = spans.iter().find(|span| span.idx == idx).unwrap();
            json!([idx, span.start, span.end, span.track, segment["speaker"], segment["text"], words.get(&idx)])
        })
        .collect()
}

fn speakers(state: &AppState, id: &str) -> Value {
    Value::Array(store::speakers(&state.app_db.lock().unwrap(), id).unwrap())
}

/// L’empreinte d’un passage, comme `diarize::print` la prend : sa piste, ses bornes en millisecondes.
fn print_of(answer: &dyn Fn(&Value) -> Value, wav: &Path, track: Option<usize>, start: u64, end: u64) -> Vec<f32> {
    let wav = if track.is_some() { tracks_of(wav) } else { wav.to_path_buf() };
    let reply = answer(&json!({ "wav": wav, "channel": track, "ranges": [[start * RATE / 1000, end * RATE / 1000]] }));
    reply["embedding"].as_array().into_iter().flatten().map(|value| value.as_f64().unwrap_or(0.0) as f32).collect()
}

/// L’enregistrement du produit (`meetings::recording::record`) sur des flux qui rendent tout le son d’un coup.
fn record(state: &AppState, id: &str, mic: Vec<f32>, system: Vec<f32>, cutting: Option<Cutting>) -> Vec<Item> {
    let (mic_queue, system_queue) = (capture::Queue::default(), capture::Queue::default());
    mic_queue.lock().unwrap().extend(mic);
    system_queue.lock().unwrap().extend(system);
    let (ready, answer) = std::sync::mpsc::channel();
    ready.send(Ok(system_queue)).unwrap();
    let opened = capture::Opened::fake(mic_queue, answer);
    let cutter = cutting.map_or_else(Cutter::default, Cutter::cutting);
    let (sender, mut receiver) = mpsc::unbounded_channel();
    let (settled, _known) = tokio::sync::oneshot::channel();
    meetings::recording::record(state, id, opened, cutter, &AtomicBool::new(true), &sender, &alfred::Control::default(), settled).unwrap();
    drop(sender);
    std::iter::from_fn(|| receiver.try_recv().ok()).collect()
}

/// Les passages de pistes déjà écrites (`pistes`) ou d’un son importé, avec le découpeur du produit, par les mêmes blocs
/// de 100 ms que l’enregistreur.
fn cut(folder: &Path, stereo: bool, cutting: Option<Cutting>) -> Vec<Item> {
    let wav = folder.join("audio.wav");
    let mut items = Vec::new();
    if stereo {
        let tracks = folder.join("tracks.wav");
        let total = audio_file::track_samples(&tracks);
        let read = |channel| audio_file::read_channel(&tracks, channel, 0, total).unwrap();
        let (mic, system) = (read(MIC), read(SYSTEM));
        let mut cutter = cutting.map_or_else(Cutter::default, Cutter::cutting);
        for (mic, system) in mic.chunks(1_600).zip(system.chunks(1_600)) {
            items.extend(cutter.push(mic, system));
        }
        items.extend(cutter.finish());
    } else {
        let mut chunker = cutting.map_or_else(Chunker::new, Chunker::cutting);
        for block in audio_file::read_range(&wav, 0, audio_file::samples(&wav)).unwrap().chunks(1_600) {
            items.extend(chunker.push(block).into_iter().map(Item::from));
        }
        items.extend(chunker.finish().map(Item::from));
    }
    items
}

fn samples_of(wav: &Path, channel: Option<usize>) -> Vec<f32> {
    match channel {
        Some(channel) => audio_file::read_channel(wav, channel, 0, audio_file::track_samples(wav)).unwrap(),
        None => audio_file::read_range(wav, 0, audio_file::samples(wav)).unwrap(),
    }
}

fn peak_memory() -> i64 {
    #[cfg(unix)]
    {
        // SAFETY : écrit dans la structure donnée, rien d’autre.
        let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
        unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) };
        usage.ru_maxrss as i64
    }
    #[cfg(not(unix))]
    0
}

/// Les voix gardées d’une base lue seulement : la reconnaissance et les noms à écrire s’en servent.
fn keep_voices(state: &AppState, from: &str) {
    let source = rusqlite::Connection::open_with_flags(from, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let db = state.app_db.lock().unwrap();
    store::voices(&db).unwrap();
    for voice in store::voices(&source).unwrap() {
        store::save_voice(&db, &voice).unwrap();
    }
}

fn transcriber(state: &AppState, language: &str) -> Arc<dyn Transcriber> {
    let program = PathBuf::from(std::env::var("ALFRED_BANC_EXE").expect("ALFRED_BANC_EXE"));
    let model = crate::voice::dictation_models::find("parakeet-ultra").and_then(|level| level.path()).expect("Parakeet Ultra dans le cache");
    let config = crate::voice::VoiceConfig { whisper_model: model, language: language.to_string(), ..Default::default() };
    let dictation = crate::voice::dictation::LocalDictation::of_the_built_app(&config, program);
    dictation.set_names(crate::voice::names::known(state));
    Arc::new(dictation)
}

struct Job {
    dir: PathBuf,
    out: PathBuf,
    mode: String,
    engine: String,
    kind: String,
    turns: Option<Value>,
    direct: bool,
    prints: bool,
    voices: Option<String>,
    only_voices: bool,
    before_noise_rule: bool,
}

impl Job {
    fn read(value: &Value) -> Self {
        let text = |key: &str, default: &str| value[key].as_str().unwrap_or(default).to_string();
        Self {
            dir: PathBuf::from(text("dir", "")),
            out: PathBuf::from(text("out", "")),
            mode: text("mode", "enregistrement"),
            engine: text("engine", "nemotron"),
            kind: text("kind", "reunion"),
            turns: value["turns"].as_str().map(|path| serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()),
            direct: value["direct"].as_bool().unwrap_or(false),
            prints: value["prints"].as_bool().unwrap_or(false),
            voices: value["voices"].as_str().map(str::to_string),
            only_voices: value["onlyVoices"].as_bool().unwrap_or(false),
            before_noise_rule: value["beforeNoiseRule"].as_bool().unwrap_or(false),
        }
    }
}

#[test]
#[ignore = "mesure : modèles locaux, exécutable construit et corpus"]
fn banc_du_corpus() {
    let jobs: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(std::env::var("ALFRED_BANC_JOB").expect("ALFRED_BANC_JOB")).unwrap()).unwrap();
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let mut engines = Engines::default();
    for job in jobs.iter().map(Job::read) {
        let started = Instant::now();
        let result = run(&runtime, &mut engines, &job);
        std::fs::write(&job.out, result.to_string()).unwrap();
        eprintln!("fait : {} ({:.0} s)", job.out.file_name().unwrap_or_default().to_string_lossy(), started.elapsed().as_secs_f64());
    }
}

fn run(runtime: &tokio::runtime::Runtime, engines: &mut Engines, job: &Job) -> Value {
    let data = tempfile::tempdir().unwrap();
    let state = AppState::new(data.path()).unwrap();
    let id = "20260101-000000-banc00";
    let folder = meetings::folder::dir(&state, id);
    std::fs::create_dir_all(&folder).unwrap();
    let language = "fr";
    store::create(&state.app_db.lock().unwrap(), &store::NewMeeting { id, title: "Banc", source: "record", status: "recording", language, model: "parakeet-ultra" }).unwrap();
    if let Some(from) = &job.voices {
        keep_voices(&state, from);
    }
    let cutting = (job.kind == "conversation").then(|| Cutting::conversation(crate::pill::live::Settings::default().end_silence_ms));
    let cutting = cutting.map(|cutting| if job.before_noise_rule { cutting.without_noise_rule() } else { cutting });
    let mut timings = serde_json::Map::new();
    let mut clock = Instant::now();
    let mut lap = |name: &str, clock: &mut Instant| {
        timings.insert(name.into(), json!(clock.elapsed().as_secs_f64()));
        *clock = Instant::now();
    };

    let stereo_given = audio_file::track_samples(&job.dir.join("tracks.wav")) > 0;
    let items = if job.only_voices {
        std::fs::copy(job.dir.join("audio.wav"), folder.join("audio.wav")).unwrap();
        if stereo_given {
            std::fs::copy(job.dir.join("tracks.wav"), folder.join("tracks.wav")).unwrap();
        }
        Vec::new()
    } else if job.mode == "enregistrement" {
        let (mic, system) = if stereo_given {
            (samples_of(&job.dir.join("tracks.wav"), Some(MIC)), samples_of(&job.dir.join("tracks.wav"), Some(SYSTEM)))
        } else {
            let mic = samples_of(&job.dir.join("audio.wav"), None);
            let silent = vec![0.0; mic.len()];
            (mic, silent)
        };
        record(&state, id, mic, system, cutting)
    } else {
        let stereo = job.mode == "pistes" && stereo_given;
        std::fs::copy(job.dir.join("audio.wav"), folder.join("audio.wav")).unwrap();
        if stereo {
            std::fs::copy(job.dir.join("tracks.wav"), folder.join("tracks.wav")).unwrap();
        }
        cut(&folder, stereo, cutting)
    };
    lap("decoupe", &mut clock);
    let chunks: Vec<Value> = items
        .iter()
        .filter_map(|item| match item {
            Item::Audio(chunk) => Some(json!([chunk.start * 1000 / RATE, chunk.end * 1000 / RATE, chunk.track])),
            _ => None,
        })
        .collect();

    let wav = folder.join("audio.wav");
    let duration = audio_file::samples(&wav) as f64 / RATE as f64;
    let mut result = json!({ "duration": duration, "engine": job.engine, "chunks": chunks });
    let text = (!job.only_voices).then(|| {
        let transcriber = transcriber(&state, language);
        let (sender, receiver) = mpsc::unbounded_channel();
        items.into_iter().for_each(|item| sender.send(item).unwrap_or_else(|_| panic!("file fermée")));
        drop(sender);
        runtime.block_on(meetings::transcribing::transcribe_chunks(state.clone(), id.to_string(), Ok(transcriber.clone()), receiver));
        transcriber
    });
    lap("transcription", &mut clock);
    result["transcribed"] = passages(&state, id);

    let raw = Raw::default();
    // La séparation, et qui calcule les empreintes ensuite : le moteur d’aujourd’hui ou la méthode d’avant.
    let (diarization, answer): (Diarization, Box<dyn Fn(&Value) -> Value>) = if job.engine == "avant" {
        let models = engines.windows();
        let mut ask = |args: &Value| models.answer(args);
        let stereo = audio_file::track_samples(&tracks_of(&wav)) > 0;
        let upper = (duration - WINDOW).max(0.0) + STEP;
        let (mut locals, tracks) = all_windows(&mut ask, &wav, stereo, upper, duration, &|_| {}).unwrap();
        if !tracks.per_track {
            let energies = audio_file::read_energies(&tracks_of(&wav), 0, FRAME_SAMPLES).unwrap_or_default();
            assign_sources(&mut locals, &energies);
        }
        let diarization = separate(locals, duration, None).diarization;
        let models = models.clone();
        (diarization, Box::new(move |args: &Value| models.answer(args).unwrap()))
    } else {
        let models = engines.nemotron();
        let mut separation = voices(models.clone(), wav.clone(), job.turns.clone(), raw.clone());
        separation.advance(true, &|_| {}).unwrap();
        let diarization = separation.diarization().unwrap();
        result["describe"] = json!(separation.describe());
        (diarization, Box::new(move |args: &Value| models.answer(args).unwrap()))
    };
    lap("separation", &mut clock);
    result["raw"] = json!(*raw.lock().unwrap());
    result["diarization"] = diarization_json(&diarization);
    let Some(transcriber) = text else {
        result["timings"] = Value::Object(timings);
        result["peakMemory"] = json!(peak_memory());
        return result;
    };

    let plan = meetings::cuts::split_plan(&state.app_db.lock().unwrap(), id, &diarization).unwrap();
    result["plan"] = json!(plan);
    runtime.block_on(meetings::separating::split_and_apply(&state, id, diarization.clone(), std::future::ready(Ok(transcriber.clone())), Names::Inherit)).unwrap();
    lap("recoupe_attribution", &mut clock);
    result["applied"] = json!({ "passages": passages(&state, id), "speakers": speakers(&state, id) });
    let print = |track: Option<usize>, start: u64, end: u64| print_of(&*answer, &wav, track, start, end);
    meetings::separating::keep_people(&state, id, Some(&print)).unwrap();
    lap("personnes", &mut clock);
    result["people"] = json!({ "passages": passages(&state, id), "speakers": speakers(&state, id) });
    if job.prints {
        // Ce que la conversation continue lit : chaque phrase transcrite, avant toute recoupe, sur sa piste.
        let printed: Vec<Value> = result["transcribed"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                let track = p[3].as_u64().map(|track| track as usize);
                json!(print_of(&*answer, &wav, track, p[1].as_u64().unwrap(), p[2].as_u64().unwrap()))
            })
            .collect();
        result["prints"] = Value::Array(printed);
        // La voix gardée de l’utilisateur : un son à part, comme après « Retenir cette voix ».
        let enrolment = job.dir.join("me.wav");
        if enrolment.exists() {
            let ms = audio_file::samples(&enrolment) * 1000 / RATE;
            result["enrolled"] = json!(print_of(&*answer, &enrolment, None, 0, ms));
        }
        lap("empreintes", &mut clock);
    }
    if job.direct && job.engine != "avant" {
        result["live"] = live(&state, &folder, engines.nemotron(), &result["transcribed"], job, language);
        // L’enregistrement s’arrête : la séparation complète repart des passages que le direct a déjà coupés.
        let recorded = "20260101-000000-direct";
        runtime.block_on(meetings::separating::split_and_apply(&state, recorded, diarization.clone(), std::future::ready(Ok(transcriber)), Names::Inherit)).unwrap();
        let again = |track: Option<usize>, start: u64, end: u64| print_of(&*answer, &wav, track, start, end);
        meetings::separating::keep_people(&state, recorded, Some(&again)).unwrap();
        result["afterLive"] = json!({ "passages": passages(&state, recorded), "speakers": speakers(&state, recorded) });
        lap("direct", &mut clock);
    }
    result["timings"] = Value::Object(timings);
    result["peakMemory"] = json!(peak_memory());
    result
}

/// Le direct : le son s’écrit par tranches de [`EVERY`] secondes ; à chaque tranche, les passages déjà finis, une passe
/// de séparation, l’attribution et les personnes, comme `diarize_live`. Puis la séparation finale.
fn live(state: &Arc<AppState>, source: &Path, models: Rc<Voiced>, transcribed: &Value, job: &Job, language: &str) -> Value {
    let id = "20260101-000000-direct";
    let folder = meetings::folder::dir(state, id);
    std::fs::create_dir_all(&folder).unwrap();
    store::create(&state.app_db.lock().unwrap(), &store::NewMeeting { id, title: "Direct", source: "record", status: "recording", language, model: "parakeet-ultra" }).unwrap();
    let mono = samples_of(&source.join("audio.wav"), None);
    let stereo = audio_file::track_samples(&source.join("tracks.wav")) > 0;
    let tracks: Option<(Vec<f32>, Vec<f32>)> = stereo.then(|| (samples_of(&source.join("tracks.wav"), Some(MIC)), samples_of(&source.join("tracks.wav"), Some(SYSTEM))));
    let mut mix = audio_file::create(&folder.join("audio.wav"), 1).unwrap();
    let mut pair = stereo.then(|| audio_file::create(&folder.join("tracks.wav"), 2).unwrap());
    let raw = Raw::default();
    let wav = folder.join("audio.wav");
    let mut separation = voices(models.clone(), wav.clone(), job.turns.clone(), raw.clone());
    let segments = transcribed.as_array().unwrap();
    let (mut written, mut added) = (0usize, 0usize);
    let mut passes = Vec::new();
    let mut add_until = |db: &rusqlite::Connection, until: u64| {
        while added < segments.len() && segments[added][2].as_u64().unwrap() <= until {
            let s = &segments[added];
            let idx = store::add_segment(&db, id, s[1].as_u64().unwrap(), s[2].as_u64().unwrap(), s[5].as_str().unwrap()).unwrap();
            store::set_segment_track(&db, id, idx, s[3].as_u64().map(|track| track as usize)).unwrap();
            let words: Vec<crate::voice::stt::Word> = serde_json::from_value(s[6].clone()).unwrap_or_default();
            store::set_segment_words(&db, id, idx, &words).unwrap();
            added += 1;
        }
    };
    let step = (EVERY * RATE) as usize;
    while written < mono.len() {
        let until = (written + step).min(mono.len());
        for at in written..until {
            mix.write_sample(audio_file::to_i16(mono[at])).unwrap();
            if let (Some(pair), Some((mic, system))) = (pair.as_mut(), tracks.as_ref()) {
                pair.write_sample(audio_file::to_i16(mic.get(at).copied().unwrap_or(0.0))).unwrap();
                pair.write_sample(audio_file::to_i16(system.get(at).copied().unwrap_or(0.0))).unwrap();
            }
        }
        mix.flush().unwrap();
        if let Some(pair) = pair.as_mut() {
            pair.flush().unwrap();
        }
        written = until;
        if written == mono.len() {
            break;
        }
        let at_ms = written as u64 * 1000 / RATE;
        {
            let db = state.app_db.lock().unwrap();
            add_until(&db, at_ms);
        }
        let started = Instant::now();
        if !separation.advance(false, &|_| {}).unwrap() {
            continue;
        }
        let diarization = separation.diarization().unwrap();
        meetings::speakers::apply_diarization(state, id, &diarization, Names::KeepNumbers, false).unwrap();
        meetings::separating::keep_people(state, id, None).unwrap();
        let heard = raw.lock().unwrap().values().flat_map(|turns| turns.as_array().into_iter().flatten()).filter_map(|turn| turn[1].as_u64()).max();
        passes.push(json!({
            "atMs": at_ms,
            "heardMs": heard,
            "seconds": started.elapsed().as_secs_f64(),
            "passages": passages(state, id),
            "speakers": speakers(state, id),
            "turns": turns_json(&diarization.turns),
        }));
    }
    mix.finalize().unwrap();
    if let Some(pair) = pair {
        pair.finalize().unwrap();
    }
    add_until(&state.app_db.lock().unwrap(), u64::MAX);
    separation.advance(true, &|_| {}).unwrap();
    let diarization = separation.diarization().unwrap();
    json!({ "passes": passes, "finalRaw": *raw.lock().unwrap(), "finalTurns": turns_json(&diarization.turns) })
}
