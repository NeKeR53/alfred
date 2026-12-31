//! Qui parle quand : diarisation locale d’une réunion. Nemotron-3-Diarization suit les voix ([`listen`]). La méthode
//! d’avant, sur le modèle de pyannote 3, reste pour un poste qui n’a pas encore ce modèle (il arrive en arrière-plan,
//! [`ensure_after_startup`]) ou dont le fichier est abîmé :
//!
//! 1. **Segmentation** (pyannote segmentation-3.0, ONNX, dépôt `onnx-community/pyannote-segmentation-3.0`, MIT) :
//!    des fenêtres de 10 s toutes les 2 s ; pour chaque image de 17 ms, l’une des 7 classes « personne, 1, 2, 3, 1+2,
//!    1+3, 2+3 » (trois locuteurs au plus par fenêtre, deux à la fois).
//! 2. **Empreinte de voix** (WeSpeaker ResNet34-LM, ONNX, dépôt `hbredin/wespeaker-voxceleb-resnet34-LM`, Apache 2.0) :
//!    pour chaque locuteur d’une fenêtre qui parle seul au moins 1 s, un vecteur de 256 nombres calculé sur le banc de
//!    filtres de Kaldi ([`fbank`]).
//! 3. **Regroupement** ([`cluster`]) : liaison moyenne sur la distance cosinus, petits groupes rattachés, puis vote
//!    image par image pour les tours de parole.
//!
//! Les modèles (129 Mo) se téléchargent comme les autres modèles locaux (`model_files.rs`), avec l’accord de
//! l’utilisateur. Le calcul se fait dans un processus à part (`--diarize-worker`), comme l’OCR, sur le même ONNX
//! Runtime (une seule bibliothèque liée) : une panne ne ferme pas Alfred. Une demande porte sur 2 minutes de son,
//! pour rester loin du délai de réponse du processus.

pub mod cluster;
pub mod fbank;
pub mod listen;

mod following;
use self::following::*;
pub use self::following::Live;
mod separation;
use self::separation::*;
#[cfg(test)]
pub use self::separation::assemble;
pub use self::separation::{assign_sources, join_tracks, journal, separate, similarities, system_speaks, track_levels, Tracks, MIC, SYSTEM};
mod window_answers;
use self::window_answers::*;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{json, Value};

use crate::meetings::adapters::files;
use crate::meetings::audio_file;
use crate::meetings::adapters::voice_models::{self, Models, VoiceProcess, Voiced};
use crate::kernel::error::{AppError, AppResult};
use crate::meetings::providers::{Diarization, Diarizer};
use crate::ai::api::{short_revision, unsupported, Installed, LocalModels, ModelSpec};
use crate::kernel::state::AppState;
use crate::voice::api::BoxFuture;

use cluster::{Local as LocalSpeaker, Source};

pub const SEGMENTATION: ModelSpec = ModelSpec {
    repo: "onnx-community/pyannote-segmentation-3.0",
    legacy_dir: "",
    legacy_revision: "733a93b6473d019a773298e08cefa686894b1854",
    files: &["onnx/model.onnx"],
};
pub const EMBEDDING: ModelSpec = ModelSpec {
    repo: "hbredin/wespeaker-voxceleb-resnet34-LM",
    legacy_dir: "",
    legacy_revision: "0ae88dcaf48cacdf741275d6d1a8101f45eee220",
    files: &["speaker-embedding.onnx"],
};
const EMBEDDING_BYTES: u64 = 26_530_309;
const DOWNLOAD_BYTES: u64 = listen::VOICES_BYTES + EMBEDDING_BYTES;
pub const MODEL: &str = "Nemotron-3-Diarization et WeSpeaker ResNet34";
pub const MODEL_SIZE_MB: u64 = DOWNLOAD_BYTES / (1024 * 1024);
pub const EVENT: &str = "meetings:diarization-model";

pub const WORKER_FLAG: &str = "--diarize-worker";
const WINDOW: f64 = 10.0;
pub(in crate::meetings) const WINDOW_SAMPLES: usize = 160_000;
/// Pas des fenêtres : 2 s, pour des changements de locuteur précis à la seconde près (pyannote en prend 1 s ; 5 s
/// collait les tours sur une grille de 5 s).
const STEP: f64 = 2.0;
/// Son traité par demande au processus.
const SPAN: f64 = 120.0;
/// Parole seule nécessaire pour une empreinte.
const MIN_EXCLUSIVE: f32 = 1.0;
pub const FRAME_SAMPLES: usize = 270;

pub(in crate::meetings) fn model_error(error: impl std::fmt::Display) -> AppError {
    AppError::new(format!("Séparation des voix : {error}"))
}

fn load(segmentation: &Path, embedding: &Path) -> AppResult<Models> {
    voice_models::load(segmentation, embedding).map_err(model_error)
}

fn load_voices(voices: &Path, embedding: &Path) -> AppResult<Voiced> {
    let print = voice_models::load_print(embedding).map_err(model_error)?;
    Ok(Voiced { listeners: listen::Listeners::load(voices)?, print })
}

pub fn missing_model() -> AppError {
    AppError::new(format!(
        "La séparation des voix n’est pas installée : téléchargez son modèle ({MODEL_SIZE_MB} Mo) depuis la page Réunions."
    ))
}

/// Qui sépare les voix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Engine {
    /// Nemotron-3-Diarization ([`listen`]).
    Voices,
    /// La méthode d’avant : des fenêtres de 10 s, puis un regroupement.
    Windows,
}

impl Engine {
    fn spec(self) -> &'static ModelSpec {
        match self {
            Engine::Voices => &listen::VOICES,
            Engine::Windows => &SEGMENTATION,
        }
    }

    fn flag(self) -> &'static str {
        match self {
            Engine::Voices => "voices",
            Engine::Windows => "windows",
        }
    }
}

/// Les modèles d’un moteur : ses voix, et l’empreinte. L’empreinte est la même pour les deux : une personne connue
/// reste reconnue.
fn installed_pair(data_dir: &Path, engine: Engine) -> Option<(Installed, Installed)> {
    Some((engine.spec().installed(data_dir)?, EMBEDDING.installed(data_dir)?))
}

/// Le moteur qui sert : Nemotron, sauf s’il manque ou n’a pas pu se charger et que celui d’avant est là.
fn engine(installed: &dyn Fn(&ModelSpec) -> Option<Installed>, voices_damaged: bool) -> Option<Engine> {
    installed(&EMBEDDING)?;
    let has = |engine: Engine| installed(engine.spec()).is_some();
    [(Engine::Voices, !voices_damaged), (Engine::Windows, true), (Engine::Voices, true)].into_iter().find(|&(engine, usable)| usable && has(engine)).map(|(engine, _)| engine)
}

fn engine_of(state: &AppState) -> Option<Engine> {
    let damaged = lock().damaged.as_ref().is_some_and(|(engine, _)| *engine == Engine::Voices);
    engine(&|spec| spec.installed(&state.data_dir), damaged)
}

/// Le processus de diarisation, jusqu’à la fin de son entrée.
pub fn worker_main(args: Vec<std::ffi::OsString>) -> i32 {
    let [engine, voices, embedding] = &args[..] else { return 2 };
    if engine == Engine::Voices.flag() {
        return voice_models::serve(
            || Ok((load_voices(Path::new(voices), Path::new(embedding))?, "processeur".to_string())),
            |models, args| models.answer(args),
        );
    }
    voice_models::serve(
        || Ok((load(Path::new(voices), Path::new(embedding))?, "processeur".to_string())),
        |models, args| models.answer(args),
    )
}

// ---------------------------------------------------------------------------------------------------------------
// Dans Alfred : modèle, processus, diarisation
// ---------------------------------------------------------------------------------------------------------------

#[derive(Default)]
struct ModelState {
    loaded: Option<(Engine, Arc<VoiceProcess>)>,
    downloading: Option<(u64, u64)>,
    /// Le téléchargement est celui de [`ensure_after_startup`] : la séparation d’avant sert toujours, rien à montrer.
    quiet: bool,
    error: Option<String>,
    damaged: Option<(Engine, String)>,
}

fn lock() -> std::sync::MutexGuard<'static, ModelState> {
    static STATE: OnceLock<Mutex<ModelState>> = OnceLock::new();
    STATE.get_or_init(Mutex::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn worker(state: &AppState, engine: Engine) -> AppResult<Arc<VoiceProcess>> {
    static START: Mutex<()> = Mutex::new(());
    let _start = START.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, worker)) = lock().loaded.clone().filter(|(loaded, _)| *loaded == engine) {
        return Ok(worker);
    }
    let (voices, embedding) = installed_pair(&state.data_dir, engine).ok_or_else(missing_model)?;
    let exe = std::env::current_exe().map_err(model_error)?;
    let voices_dir = voices.dir.to_string_lossy().to_string();
    match VoiceProcess::start(&exe, &[WORKER_FLAG, engine.flag(), &voices_dir], &embedding.dir) {
        Ok(worker) => {
            let worker = Arc::new(worker);
            let mut current = lock();
            current.damaged = current.damaged.take().filter(|(damaged, _)| *damaged != engine);
            current.loaded = Some((engine, worker.clone()));
            Ok(worker)
        }
        Err(error) => {
            let (spec, installed) = if engine == Engine::Voices { (&listen::VOICES, &voices) } else { (&EMBEDDING, &embedding) };
            let error = model_error(unsupported(spec, installed, &error.message));
            lock().damaged = Some((engine, error.message.clone()));
            crate::meetings::live::emit(state, EVENT, Value::Null);
            Err(error)
        }
    }
}

/// Une demande au processus ; tombé, il est relancé une fois.
fn call(state: &AppState, engine: Engine, args: &Value) -> AppResult<Value> {
    let mut last = None;
    for _ in 0..2 {
        let worker = worker(state, engine)?;
        match worker.call(args) {
            Ok(reply) => return Ok(reply),
            Err(error) => {
                let mut current = lock();
                if current.loaded.as_ref().is_some_and(|(_, loaded)| Arc::ptr_eq(loaded, &worker)) {
                    current.loaded = None;
                }
                last = Some(error);
            }
        }
    }
    Err(model_error(last.map(|error| error.message).unwrap_or_else(|| "calcul impossible".into())))
}

/// L’empreinte d’une voix, prise sur ces plages (échantillons) d’une piste : pour garder la voix de quelqu’un après la
/// réunion, quand les empreintes sont effacées.
pub fn print(state: &AppState, wav: &Path, track: Option<usize>, ranges: &[[u64; 2]]) -> AppResult<Vec<f32>> {
    let engine = engine_of(state).ok_or_else(missing_model)?;
    let wav = if track.is_some() { tracks_of(wav) } else { wav.to_path_buf() };
    let reply = call(state, engine, &json!({ "wav": wav, "channel": track, "ranges": ranges }))?;
    let print: Vec<f32> = reply["embedding"].as_array().into_iter().flatten().map(|value| value.as_f64().unwrap_or(0.0) as f32).collect();
    if print.is_empty() {
        return Err(model_error("aucune empreinte"));
    }
    Ok(print)
}

/// Arrête le processus (fin d’une diarisation) : il rend sa mémoire.
pub fn release() {
    lock().loaded = None;
}

pub fn model_status(state: &AppState) -> Value {
    let installed = engine_of(state).and_then(|engine| installed_pair(&state.data_dir, engine));
    let current = lock();
    let downloading = current.downloading.filter(|_| !current.quiet);
    let status = if downloading.is_some() {
        "downloading"
    } else if current.damaged.is_some() {
        "damaged"
    } else if installed.is_some() {
        "ready"
    } else {
        "missing"
    };
    json!({
        "model": MODEL,
        "sizeMb": MODEL_SIZE_MB,
        "status": status,
        "received": downloading.map(|(received, _)| received),
        "total": downloading.map(|(_, total)| total),
        "error": current.error,
        "damaged": current.damaged.as_ref().map(|(_, message)| message),
        "revision": installed.map(|(voices, _)| short_revision(&voices.revision)),
    })
}

pub fn installed(state: &AppState) -> bool {
    engine_of(state).is_some()
}

/// Attente au démarrage d’Alfred avant le téléchargement de fond : le démarrage passe d’abord, puis l’aiguilleur.
const STARTUP_DELAY: std::time::Duration = std::time::Duration::from_secs(60);

/// Un poste qui sépare déjà les voix avec les modèles d’avant reçoit Nemotron en arrière-plan, une fois par lancement
/// d’Alfred. Ce qui est installé sert en attendant. Une panne va au journal : le prochain lancement réessaie.
pub fn ensure_after_startup(state: &Arc<AppState>) {
    if cfg!(test) {
        return;
    }
    let state = Arc::downgrade(state);
    let _ = std::thread::Builder::new().name("voices-download".into()).spawn(move || {
        std::thread::sleep(STARTUP_DELAY);
        let Some(state) = state.upgrade() else { return };
        if installed_pair(&state.data_dir, Engine::Windows).is_some() && listen::VOICES.installed(&state.data_dir).is_none() {
            log::info!("Séparation des voix : nouveau modèle, téléchargement en arrière-plan ({} Mo)", listen::VOICES_BYTES / (1024 * 1024));
            fetch(state, true);
        }
    });
}

/// Télécharge les deux modèles, en vérifiant chaque fichier.
pub fn download(state: Arc<AppState>) {
    fetch(state, false);
}

fn fetch(state: Arc<AppState>, quiet: bool) {
    {
        let mut current = lock();
        if current.downloading.is_some() {
            // Demandé pendant le téléchargement de fond : il se montre.
            current.quiet &= quiet;
            return;
        }
        current.downloading = Some((0, DOWNLOAD_BYTES));
        current.quiet = quiet;
        current.error = None;
    }
    crate::kernel::blocking::spawn(async move {
        let mut result = Ok(String::new());
        for (spec, offset, bytes) in [(&listen::VOICES, 0, listen::VOICES_BYTES), (&EMBEDDING, listen::VOICES_BYTES, EMBEDDING_BYTES)] {
            // En arrière-plan, l’empreinte est déjà là : elle ne change pas toute seule.
            if quiet && spec.installed(&state.data_dir).is_some() {
                continue;
            }
            let notifier = state.clone();
            let notified = std::sync::atomic::AtomicU64::new(0);
            let models = state.port::<dyn LocalModels>();
            result = models.fetch(spec, &state, bytes, &model_error, Box::new(move |received, _| {
                lock().downloading = Some((offset + received, DOWNLOAD_BYTES));
                if received >= notified.load(std::sync::atomic::Ordering::Relaxed) + 2 * 1024 * 1024 {
                    notified.store(received, std::sync::atomic::Ordering::Relaxed);
                    crate::meetings::live::emit(&notifier, EVENT, Value::Null);
                }
            }))
            .await;
            if result.is_err() {
                break;
            }
        }
        {
            let mut current = lock();
            current.downloading = None;
            let error = result.err().map(|error| error.message);
            if let Some(error) = &error {
                log::warn!("{error}");
            } else {
                current.damaged = None;
            }
            current.error = error.filter(|_| !current.quiet);
        }
        crate::meetings::live::emit(&state, EVENT, Value::Null);
    });
}

/// La diarisation sur cet ordinateur.
pub struct Local {
    state: Arc<AppState>,
}

impl Local {
    pub fn new(state: Arc<AppState>) -> Self {
        Self { state }
    }
}

impl Diarizer for Local {
    fn diarize<'a>(&'a self, wav: &'a Path, participants: Option<usize>, progress: &'a (dyn Fn(f32) + Send + Sync)) -> BoxFuture<'a, AppResult<Diarization>> {
        Box::pin(async move {
            let started = std::time::Instant::now();
            if engine_of(&self.state).ok_or_else(missing_model)? == Engine::Voices {
                let mut voices = listen_with(self.state.clone(), wav.to_path_buf());
                voices.max_voices = participants;
                let result = crate::kernel::blocking::run(|| whole(&mut voices, "Séparation complète", progress));
                // Le modèle ne se charge pas : la séparation d’avant prend le relais si elle est là.
                if result.is_ok() || engine_of(&self.state) == Some(Engine::Voices) {
                    return result;
                }
            }
            let duration = super::audio_file::samples(wav) as f64 / 16_000.0;
            let upper = (duration - WINDOW).max(0.0) + STEP;
            let state = self.state.clone();
            let mut ask = |args: &Value| crate::kernel::blocking::run(|| call(&state, Engine::Windows, args));
            let stereo = super::audio_file::track_samples(&tracks_of(wav)) > 0;
            let (mut locals, tracks) = all_windows(&mut ask, wav, stereo, upper, duration, progress)?;
            let (wav, dir) = (wav.to_path_buf(), wav.parent().map(Path::to_path_buf).unwrap_or_default());
            Ok(crate::kernel::blocking::run(move || {
                let energies = super::audio_file::read_energies(&tracks_of(&wav), 0, FRAME_SAMPLES).unwrap_or_default();
                if !tracks.per_track {
                    assign_sources(&mut locals, &energies);
                }
                let separation = separate(locals, duration, participants);
                let levels = track_levels(&energies);
                journal_separation(&dir, &format!("Séparation complète ({})", wav.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()), &separation, participants, started.elapsed(), &levels, &tracks);
                separation.diarization
            }))
        })
    }
}

fn listen_with(state: Arc<AppState>, wav: PathBuf) -> listen::Voices {
    listen::Voices::new(Box::new(move |args: &Value| call(&state, Engine::Voices, args)), wav)
}

/// Écoute tout ce qui reste d’une réunion et rend la séparation finale.
fn whole(voices: &mut listen::Voices, what: &str, progress: &dyn Fn(f32)) -> AppResult<Diarization> {
    let started = std::time::Instant::now();
    voices.advance(true, progress)?;
    let diarization = voices.diarization()?;
    journal_voices(voices, what, started);
    Ok(diarization)
}

fn journal_voices(voices: &listen::Voices, what: &str, started: std::time::Instant) {
    let line = format!("{what} : calcul {:.1} s. {}", started.elapsed().as_secs_f64(), voices.describe());
    journal(voices.wav().parent().unwrap_or(Path::new("")), &line);
}

pub async fn handle(state: &Arc<AppState>, command: &str, _args: &Value) -> Option<AppResult<Value>> {
    match command {
        "meetings.diarization.model" => Some(Ok(model_status(state))),
        "meetings.diarization.download" => Some({
            download(state.clone());
            Ok(model_status(state))
        }),
        _ => None,
    }
}

/// Pour les essais sur de vrais enregistrements : la diarisation complète de chaque son dans ce processus (ONNX
/// Runtime n’y charge les modèles qu’une fois), avec les modèles du cache de Hugging Face. Rend aussi le temps de calcul.
#[cfg(test)]
pub(crate) fn diarize_with_hub_models(wavs: &[PathBuf]) -> Vec<(Diarization, std::time::Duration)> {
    let cache = crate::ai::api::hub_cache();
    let segmentation = SEGMENTATION.installed_in(Path::new("/nonexistent"), &cache).expect("segmentation dans le cache");
    let embedding = EMBEDDING.installed_in(Path::new("/nonexistent"), &cache).expect("empreinte dans le cache");
    let models = load(&segmentation.dir, &embedding.dir).unwrap();
    wavs.iter()
        .map(|wav| {
            let started = std::time::Instant::now();
            let duration = super::audio_file::samples(wav) as f64 / 16_000.0;
            let mut locals = Vec::new();
            let mut from = 0.0;
            while from < (duration - WINDOW).max(0.0) + STEP {
                locals.extend(locals_of(&models.answer(&json!({ "wav": wav, "from": from, "to": from + SPAN })).unwrap()));
                from += SPAN;
            }
            let diarization = assemble(locals, duration, None);
            (diarization, started.elapsed())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nemotron sert dès qu’il est là. Absent ou abîmé, la séparation d’avant prend le relais ; rien n’est perdu.
    #[test]
    fn the_former_engine_serves_until_the_new_one_works() {
        let (data, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let chosen = |damaged| engine(&|spec| spec.installed_in(data.path(), cache.path()), damaged);
        let install = |spec: &ModelSpec| {
            for file in spec.files {
                let path = spec.snapshot_dir(cache.path(), spec.legacy_revision).join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, "modèle").unwrap();
            }
        };
        install(&EMBEDDING);
        assert_eq!(chosen(false), None);
        install(&SEGMENTATION);
        assert_eq!(chosen(false), Some(Engine::Windows));
        install(&listen::VOICES);
        assert_eq!(chosen(false), Some(Engine::Voices));
        assert_eq!(chosen(true), Some(Engine::Windows));
        SEGMENTATION.remove_from_cache(cache.path()).unwrap();
        assert_eq!(chosen(true), Some(Engine::Voices), "seul moteur : l’erreur se dit");
    }

    #[test]
    fn active_frames_become_ranges_and_back() {
        let active = [false, true, true, false, true];
        assert_eq!(ranges(&active), vec![[1, 3], [4, 5]]);
        let reply = json!({ "windows": [{ "start": 5.0, "frames": 5, "locals": [{ "ranges": [[1, 3], [4, 5]], "exclusive": 1.5, "embedding": [0.5, 0.5] }] }] });
        let locals = locals_of(&reply);
        assert_eq!(locals[0].active, active);
        assert_eq!(locals[0].embedding.as_deref(), Some(&[0.5f32, 0.5][..]));
    }

    #[test]
    fn each_window_speaker_takes_the_track_where_it_speaks() {
        let frames = 10;
        let local = |from: usize, to: usize| LocalSpeaker {
            window_start: 0.0,
            active: (0..frames).map(|i| i >= from && i < to).collect(),
            exclusive: 1.0,
            embedding: None,
            source: Source::Unknown,
        };
        let mut locals = vec![local(0, 4), local(5, 9), local(3, 6)];
        // Images 0-4 : le micro ; 5-9 : le son du système (avec un peu d’écho dans le micro).
        let mut energies: Vec<(f32, f32)> = (0..12).map(|i| if i <= 4 { (0.01, 0.0) } else { (0.001, 0.02) }).collect();
        // Le marquage, gardé pour le jour où il tiendra compte du bruit de fond.
        classify_sources(&mut locals, &energies);
        assert_eq!(locals.iter().map(|l| l.source).collect::<Vec<_>>(), vec![Source::Mic, Source::System, Source::Unknown]);
        // Désactivé : tout reste inconnu, le regroupement ne sépare rien d’office.
        const { assert!(!SOURCES) };
        assign_sources(&mut locals, &energies);
        assert!(locals.iter().all(|l| l.source == Source::Unknown));
        // Sans son du système : tout reste inconnu.
        energies.iter_mut().for_each(|e| e.1 = 0.0);
        classify_sources(&mut locals, &energies);
        assert!(locals.iter().all(|l| l.source == Source::Unknown));
        // Sans pistes (import) : de même.
        classify_sources(&mut locals, &[]);
        assert!(locals.iter().all(|l| l.source == Source::Unknown));
    }

    /// Un faux processus de diarisation : une fenêtre par pas de 2 s. Le son du système a une voix distante (ou rien
    /// qu’un bruit sans empreinte) ; le micro, la voix de la personne au micro, l’écho de la voix distante et une
    /// personne de la salle qui parle surtout en même temps que la visio ; le son mélangé, une seule voix.
    fn fake_worker(system_voice: bool, calls: &mut Vec<Option<u64>>) -> impl FnMut(&Value) -> AppResult<Value> + '_ {
        move |args: &Value| {
            let channel = args["channel"].as_u64();
            calls.push(channel);
            let locals = match channel {
                Some(1) if system_voice => json!([{ "ranges": [[150, 300]], "exclusive": 2.5, "embedding": [0.0, 1.0, 0.0, 0.0] }]),
                Some(1) => json!([{ "ranges": [[150, 160]], "exclusive": 0.1, "embedding": null }]),
                Some(_) => json!([
                    { "ranges": [[0, 150]], "exclusive": 2.5, "embedding": [1.0, 0.0, 0.0, 0.0] },
                    { "ranges": [[180, 330]], "exclusive": 2.5, "embedding": [0.0, 0.0, 1.0, 0.0] },
                    { "ranges": [[154, 304]], "exclusive": 2.5, "embedding": [0.1, 1.0, 0.0, 0.1] }
                ]),
                None => json!([{ "ranges": [[0, 300]], "exclusive": 3.0, "embedding": [1.0, 0.0, 0.0, 0.0] }]),
            };
            let (from, to) = (args["from"].as_f64().unwrap(), args["to"].as_f64().unwrap());
            let mut windows = Vec::new();
            let mut start = (from / STEP).ceil() * STEP;
            while start < to {
                windows.push(json!({ "start": start, "frames": 589, "locals": locals }));
                start += STEP;
            }
            Ok(json!({ "windows": windows }))
        }
    }

    #[test]
    fn voices_are_separated_track_by_track_and_the_microphone_can_hold_several_people() {
        let (duration, wav) = (40.0, Path::new("/réunion/audio.wav"));
        let upper = (duration - WINDOW).max(0.0) + STEP;
        let mut calls = Vec::new();
        let (locals, tracks) = all_windows(&mut fake_worker(true, &mut calls), wav, true, upper, duration, &|_| {}).unwrap();
        // Le son du système d’abord, puis le micro ; jamais le son mélangé.
        assert_eq!(calls, vec![Some(1), Some(0)]);
        assert!(tracks.per_track);
        assert_eq!((tracks.mic, tracks.system, tracks.echoes), (48, 16, 16));
        assert!(tracks.describe().contains("16 écho retirées"), "{}", tracks.describe());
        let separation = separate(locals, duration, None);
        // Deux voix au micro (la personne au micro et une personne de la salle), une dans la visio ; l’écho ne fait
        // pas de voix de plus.
        let mut sources = separation.diarization.sources.clone();
        sources.sort_by_key(|s| *s as usize);
        assert_eq!(sources, vec![Source::Mic, Source::Mic, Source::System]);
        // Le nombre de participants reste global : deux, et jamais le micro avec la visio.
        let capped = separate(all_windows(&mut fake_worker(true, &mut Vec::new()), wav, true, upper, duration, &|_| {}).unwrap().0, duration, Some(2));
        let mut capped_sources = capped.diarization.sources.clone();
        capped_sources.sort_by_key(|s| *s as usize);
        assert_eq!(capped_sources, vec![Source::Mic, Source::System]);
    }

    #[test]
    fn without_voices_in_the_system_sound_the_mixed_sound_is_separated_as_before() {
        let (duration, wav) = (40.0, Path::new("/réunion/audio.wav"));
        let upper = (duration - WINDOW).max(0.0) + STEP;
        let mut calls = Vec::new();
        let (locals, tracks) = all_windows(&mut fake_worker(false, &mut calls), wav, true, upper, duration, &|_| {}).unwrap();
        assert_eq!(calls, vec![Some(1), None]);
        assert!(!tracks.per_track && tracks.stereo);
        assert_eq!(tracks.describe(), "son mélangé (aucune voix dans le son du système)");
        assert!(locals.iter().all(|l| l.source == Source::Unknown));
        assert_eq!(separate(locals, duration, None).diarization.embeddings.len(), 1);
        // Sans pistes (import) : le son mélangé seul.
        let mut calls = Vec::new();
        let (_, tracks) = all_windows(&mut fake_worker(true, &mut calls), wav, false, upper, duration, &|_| {}).unwrap();
        assert_eq!(calls, vec![None]);
        assert_eq!(tracks.describe(), "son mélangé (pas de pistes)");
    }

    #[test]
    fn the_journal_gives_the_median_and_floor_of_each_track() {
        // Micro : RMS 0,1 sur 9 images, 0,01 sur 1 ; système : bruit constant de RMS 0,02.
        let energies: Vec<(f32, f32)> = (0..10).map(|i| (if i == 0 { 1e-4 } else { 1e-2 }, 4e-4)).collect();
        assert_eq!(
            track_levels(&energies),
            "micro : RMS médian 0.1000, plancher (10e centile) 0.0100 ; son du système : RMS médian 0.0200, plancher (10e centile) 0.0200"
        );
        assert_eq!(track_levels(&[]), "pistes absentes");
    }

    /// Une empreinte effacée à la fin de la réunion se recalcule depuis le son : elle reconnaît la même personne, et pas une
    /// autre. Deux voix de synthèse, un fichier chacune : `ALFRED_PRINT_A=… ALFRED_PRINT_B=… cargo test --lib
    /// a_print_comes_back_from_the_sound -- --ignored --nocapture`.
    #[test]
    #[ignore = "vrais modèles : lit le cache de Hugging Face"]
    fn a_print_comes_back_from_the_sound() {
        let installed = |spec: &ModelSpec| spec.installed_in(Path::new("/nonexistent"), &crate::ai::api::hub_cache()).expect("modèle dans le cache").dir;
        let models = load(&installed(&SEGMENTATION), &installed(&EMBEDDING)).unwrap();
        // Les deux moitiés d’un son : ce qu’il a dit d’abord, puis le reste.
        let halves = |name: &str| {
            let wav = PathBuf::from(std::env::var(name).unwrap_or_else(|_| panic!("{name}")));
            let end = super::super::audio_file::samples(&wav) as u64;
            [[0, end / 2], [end / 2, end]].map(|range| {
                let reply = models.answer(&json!({ "wav": wav, "channel": null, "ranges": [range] })).unwrap();
                reply["embedding"].as_array().unwrap().iter().map(|value| value.as_f64().unwrap() as f32).collect::<Vec<f32>>()
            })
        };
        let (a, b) = (halves("ALFRED_PRINT_A"), halves("ALFRED_PRINT_B"));
        let (same, other) = ([cluster::cosine(&a[0], &a[1]), cluster::cosine(&b[0], &b[1])], cluster::cosine(&a[0], &b[1]));
        eprintln!("même voix : {same:.2?} ; l’autre : {other:.2}");
        assert!(same.iter().all(|same| *same >= super::super::VOICE_MATCH) && other < super::super::EXPECTED_VOICE_MATCH);
    }

    /// Bout à bout sur les vrais modèles, s’ils sont dans le cache de Hugging Face, et un son de test :
    /// `MEETING_TEST_WAV=… cargo test diarize_a_real_recording -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn diarize_a_real_recording() {
        let wav = PathBuf::from(std::env::var("MEETING_TEST_WAV").expect("MEETING_TEST_WAV"));
        let cache = crate::ai::api::hub_cache();
        let segmentation = SEGMENTATION.installed_in(Path::new("/nonexistent"), &cache).expect("segmentation dans le cache");
        let embedding = EMBEDDING.installed_in(Path::new("/nonexistent"), &cache).expect("empreinte dans le cache");
        let started = std::time::Instant::now();
        let models = load(&segmentation.dir, &embedding.dir).unwrap();
        let run = |wav: &Path| {
            let duration = super::super::audio_file::samples(wav) as f64 / 16_000.0;
            let mut locals = Vec::new();
            let mut from = 0.0;
            while from < (duration - WINDOW).max(0.0) + STEP {
                locals.extend(locals_of(&models.answer(&json!({ "wav": wav, "from": from, "to": from + SPAN })).unwrap()));
                from += SPAN;
            }
            (locals, duration)
        };
        let (locals, duration) = run(&wav);
        let computed = started.elapsed();
        let embeddings: Vec<&Vec<f32>> = locals.iter().filter_map(|l| l.embedding.as_ref()).collect();
        let result = assemble(locals.clone(), duration, None);
        eprintln!("{duration:.1} s de son : {} fenêtres-locuteurs, {} empreintes, calcul {:.2} s, {} locuteurs", locals.len(), embeddings.len(), computed.as_secs_f64(), result.embeddings.len());
        for turn in &result.turns {
            eprintln!("  {:7.2} → {:7.2}  locuteur {}", turn.start, turn.end, turn.speaker + 1);
        }
        // Une seconde réunion avec les mêmes voix : similarité des empreintes moyennes, pour calibrer `VOICE_MATCH`.
        if let Ok(other) = std::env::var("MEETING_TEST_WAV2") {
            let (locals2, duration2) = run(Path::new(&other));
            let second = assemble(locals2, duration2, None);
            for (i, a) in result.embeddings.iter().enumerate() {
                let row: Vec<String> = second.embeddings.iter().map(|b| format!("{:.2}", cluster::cosine(a, b))).collect();
                eprintln!("  locuteur {} / seconde réunion : {}", i + 1, row.join("  "));
            }
            for (i, a) in result.embeddings.iter().enumerate() {
                let row: Vec<String> = result.embeddings.iter().map(|b| format!("{:.2}", cluster::cosine(a, b))).collect();
                eprintln!("  locuteur {} / même réunion : {}", i + 1, row.join("  "));
            }
        }
        if let Ok(expected) = std::env::var("MEETING_TEST_SPEAKERS") {
            assert_eq!(result.embeddings.len(), expected.parse::<usize>().unwrap());
        }
    }
}

// En fin de fichier : `rust-messages.mjs` arrête de lire au premier module de test.
#[cfg(test)]
#[path = "banc_tests.rs"]
mod banc;
#[cfg(test)]
#[path = "banc_corpus_tests.rs"]
mod banc_corpus;
