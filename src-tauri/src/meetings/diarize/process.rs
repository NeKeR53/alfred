//! Le moteur qui sert et son processus : le choisir, le lancer, l’interroger, l’arrêter.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{json, Value};

use super::listen;
use super::separation::tracks_of;
use super::models::{missing_model, model_error, Engine, EMBEDDING, EVENT, VOICES, WORKER_FLAG};
use crate::ai::api::{unsupported, Installed, ModelSpec};
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;
use crate::meetings::adapters::voice_models::VoiceProcess;
use crate::meetings::live;

#[derive(Default)]
pub(super) struct ModelState {
    pub(super) loaded: Option<(Engine, Arc<VoiceProcess>)>,
    pub(super) downloading: Option<(u64, u64)>,
    /// Le téléchargement est celui de [`ensure_after_startup`] : la séparation d’avant sert toujours, rien à montrer.
    pub(super) quiet: bool,
    pub(super) error: Option<String>,
    pub(super) damaged: Option<(Engine, String)>,
}

pub(super) fn lock() -> std::sync::MutexGuard<'static, ModelState> {
    static STATE: OnceLock<Mutex<ModelState>> = OnceLock::new();
    STATE.get_or_init(Mutex::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Les modèles d’un moteur : ses voix, et l’empreinte. L’empreinte est la même pour les deux : une personne connue
/// reste reconnue.
pub(super) fn installed_pair(data_dir: &Path, engine: Engine) -> Option<(Installed, Installed)> {
    Some((engine.spec().installed(data_dir)?, EMBEDDING.installed(data_dir)?))
}

/// Le moteur qui sert : Nemotron, sauf s’il manque ou n’a pas pu se charger et que celui d’avant est là.
pub(super) fn engine(installed: &dyn Fn(&ModelSpec) -> Option<Installed>, voices_damaged: bool) -> Option<Engine> {
    installed(&EMBEDDING)?;
    let has = |engine: Engine| installed(engine.spec()).is_some();
    [(Engine::Voices, !voices_damaged), (Engine::Windows, true), (Engine::Voices, true)].into_iter().find(|&(engine, usable)| usable && has(engine)).map(|(engine, _)| engine)
}

pub(super) fn engine_of(state: &AppState) -> Option<Engine> {
    let damaged = lock().damaged.as_ref().is_some_and(|(engine, _)| *engine == Engine::Voices);
    engine(&|spec| spec.installed(&state.data_dir), damaged)
}

pub(super) fn worker(state: &AppState, engine: Engine) -> AppResult<Arc<VoiceProcess>> {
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
            let (spec, installed) = if engine == Engine::Voices { (&VOICES, &voices) } else { (&EMBEDDING, &embedding) };
            let error = model_error(unsupported(spec, installed, &error.message));
            lock().damaged = Some((engine, error.message.clone()));
            live::emit(state, EVENT, Value::Null);
            Err(error)
        }
    }
}

/// Une demande au processus ; tombé, il est relancé une fois.
pub(super) fn call(state: &AppState, engine: Engine, args: &Value) -> AppResult<Value> {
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

pub fn installed(state: &AppState) -> bool {
    engine_of(state).is_some()
}

pub(super) fn listen_with(state: Arc<AppState>, wav: PathBuf) -> listen::Voices {
    listen::Voices::new(Box::new(move |args: &Value| call(&state, Engine::Voices, args)), wav)
}
