//! Le modèle des décisions apprises : le lecteur (Qwen3.5-0.8B en GGUF, par llama.cpp) et le moteur vega-U, chargés
//! une seule fois pour toutes les décisions, dans leur propre processus (`--learned-worker`). Une panne du pilote
//! graphique ne ferme pas Alfred. Le processus s’arrête après [`IDLE`] sans usage ; il se relance sur le processeur
//! seul si la carte graphique tombe.
//!
//! Le processus lit un texte pour une question et rend deux choses : les traits figés que lit la tête d’une décision
//! (6 144 nombres), et la réponse du moteur seul (avant tout apprentissage). La tête et la calibration de chaque
//! décision restent dans Alfred : elles coûtent quelques dizaines de milliers d’opérations.

use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::vega::{self, EngineAnswer, Question};
use crate::ai::adapters::compute_process::{self, Process, Stopped};
use crate::ai::adapters::reader::{self, Reader};
use crate::ai::model_files::{short_revision, unsupported, Installed, ModelSpec};
use crate::kernel::contracts::user::Presence;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

/// Le moteur vega-U (Apache-2.0) : configuration, moteur de 14,3 M paramètres, port et statistiques du lecteur.
pub const ENGINE: ModelSpec = ModelSpec {
    repo: "nandakishorm/vega-U",
    legacy_dir: "vega-U",
    legacy_revision: "0086015d15fcb924d8d734deaecefa85dec5457e",
    files: &["vega_config.json", "engine.safetensors", "port.safetensors", "stats.npz"],
};

/// Le lecteur, en Q8_0 : moitié moins lourd que le BF16, aussi rapide sur Metal, plus rapide sur le processeur. Une
/// décision apprend sur les traits de ce même fichier : l’écart au BF16 (cosinus ≥ 0,997) ne se voit pas.
pub const READER: ModelSpec = ModelSpec {
    repo: "ggml-org/Qwen3.5-0.8B-GGUF",
    legacy_dir: "qwen3.5-0.8b-gguf",
    legacy_revision: "1c0b5292de5ccd62235595d1557c0d70d46c3d9d",
    files: &["Qwen3.5-0.8B-Q8_0.gguf"],
};

pub(super) const ENGINE_BYTES: u64 = 65_891_762;

pub(super) const READER_BYTES: u64 = 833_590_240;

/// Taille annoncée avant le téléchargement, en Mo de 1 024 Ko.
pub const MODEL_SIZE_MB: u64 = (ENGINE_BYTES + READER_BYTES) / (1024 * 1024);

/// Contexte du lecteur : une demande de la pastille et la liste des agents tiennent en quelques centaines de jetons.
pub const CONTEXT: usize = 2048;

/// Sans usage pendant ce temps, le processus rend sa mémoire.
pub const IDLE: Duration = Duration::from_secs(600);

const REPLY_TIMEOUT: Duration = Duration::from_secs(30);

pub(super) fn model_error(detail: impl std::fmt::Display) -> AppError {
    AppError::new(format!("Décisions apprises : {detail}"))
}

pub fn missing_model() -> AppError {
    model_error("le modèle n’est pas installé (Laya 0.5, téléchargé en arrière-plan au premier usage de la pastille)")
}

/// Une question telle qu’envoyée au processus.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Asked {
    pub kind: vega::Kind,
    pub instructions: String,
    pub labels: Vec<String>,
    pub criteria: Vec<String>,
}

impl Asked {
    pub fn of(question: &Question) -> Self {
        Self { kind: question.kind, instructions: question.instructions.clone(), labels: question.labels.clone(), criteria: question.criteria.clone() }
    }

    pub fn question(&self) -> Question {
        Question { kind: self.kind, instructions: self.instructions.clone(), labels: self.labels.clone(), criteria: self.criteria.clone() }
    }
}

/// Une lecture : les traits de la tête, la réponse du moteur seul, et ce qu’elle a coûté.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Read {
    pub features: Vec<f32>,
    pub engine: EngineAnswer,
    pub tokens: usize,
    pub ms: u64,
}

pub fn encode_f32(values: &[f32]) -> String {
    let bytes: Vec<u8> = values.iter().flat_map(|value| value.to_le_bytes()).collect();
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

pub fn decode_f32(text: &str) -> Result<Vec<f32>, String> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(text).map_err(|error| error.to_string())?;
    if bytes.len() % 4 != 0 {
        return Err("traits de taille inattendue".into());
    }
    Ok(bytes.chunks_exact(4).map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])).collect())
}

fn read_json(read: &Read) -> Value {
    json!({ "features": encode_f32(&read.features), "engine": read.engine, "tokens": read.tokens, "ms": read.ms })
}

fn read_of(value: &Value) -> Result<Read, String> {
    Ok(Read {
        features: decode_f32(value["features"].as_str().ok_or("traits absents")?)?,
        engine: serde_json::from_value(value["engine"].clone()).map_err(|error| error.to_string())?,
        tokens: value["tokens"].as_u64().unwrap_or(0) as usize,
        ms: value["ms"].as_u64().unwrap_or(0),
    })
}

/// Le lecteur et le moteur, chargés ensemble.
pub struct Laya {
    reader: Reader,
    engine: vega::Engine,
}

impl Laya {
    pub fn load(gguf: &Path, engine_dir: &Path, cpu_only: bool) -> Result<Self, String> {
        let engine = vega::Engine::load(engine_dir)?;
        let threads = (std::thread::available_parallelism().map_or(4, std::num::NonZeroUsize::get) / 2).clamp(2, 8) as i32;
        let reader = Reader::load(gguf, cpu_only, threads, CONTEXT as i32)?;
        if reader.width() != engine.config.d_model {
            return Err(format!("le lecteur a {} dimensions, le moteur en attend {}", reader.width(), engine.config.d_model));
        }
        Ok(Self { reader, engine })
    }

    pub fn device(&self) -> String {
        match self.reader.device().as_str() {
            "CPU" => "processeur".to_string(),
            gpu => gpu.to_string(),
        }
    }

    /// Lit `text` pour `question` : traits de la tête et réponse du moteur.
    pub fn read(&mut self, text: &str, question: &Question) -> Result<Read, String> {
        let started = Instant::now();
        let config = &self.engine.config;
        let reader = &mut self.reader;
        let prompt = {
            let tokenize = |piece: &str| reader.tokenize(piece);
            vega::build_prompt(&tokenize, text, question, config, CONTEXT)?
        };
        let layers = config.read_layers();
        let wanted: Vec<i32> = layers.iter().map(|layer| *layer as i32).collect();
        let hidden = reader.read(&prompt.ids, &wanted)?;
        let reading = vega::pool(&hidden, &layers, &prompt, config, config.d_model)?;
        let engine = self.engine.decide(&reading, question.kind);
        Ok(Read { features: reading.features().to_vec(), engine, tokens: prompt.ids.len(), ms: started.elapsed().as_millis() as u64 })
    }
}

/// Premier argument qui fait de l’exécutable le processus des décisions apprises ; suivent `gpu` ou `cpu`, le chemin
/// du lecteur (GGUF), puis le dossier du moteur.
pub const WORKER_FLAG: &str = "--learned-worker";

/// Le processus, jusqu’à la fin de son entrée.
pub fn worker_main(args: Vec<std::ffi::OsString>) -> i32 {
    let [mode, gguf, dir] = &args[..] else { return 2 };
    compute_process::serve(
        || {
            let mut laya = Laya::load(Path::new(gguf), Path::new(dir), mode == "cpu").map_err(AppError::new)?;
            // Une lecture à blanc : la carte y prépare ses programmes, et un pilote qui ne va pas se voit.
            let warm = Question::choice("Is this a greeting?", &[("yes".into(), String::new()), ("no".into(), String::new())]);
            laya.read("Bonjour", &warm).map_err(AppError::new)?;
            let device = laya.device();
            Ok((Mutex::new(laya), device))
        },
        |laya, args| {
            let text = args["text"].as_str().ok_or_else(|| AppError::new("texte absent"))?;
            let asked: Asked = serde_json::from_value(args["question"].clone()).map_err(|error| AppError::new(error.to_string()))?;
            let mut laya = laya.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            laya.read(text, &asked.question()).map(|read| read_json(&read)).map_err(AppError::new)
        },
    )
}

#[derive(Default)]
pub(super) struct ModelState {
    /// Le processus, et s’il calcule sur le processeur seul.
    pub(super) loaded: Option<(Arc<Process>, bool)>,
    pub(super) last_use: Option<Instant>,
    pub(super) downloading: Option<(u64, u64)>,
    pub(super) error: Option<String>,
    pub(super) damaged: Option<String>,
}

pub(super) fn lock() -> std::sync::MutexGuard<'static, ModelState> {
    static STATE: OnceLock<Mutex<ModelState>> = OnceLock::new();
    STATE.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Un seul chargement à la fois.
fn starting() -> std::sync::MutexGuard<'static, ()> {
    static START: Mutex<()> = Mutex::new(());
    START.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Les deux parties installées : le lecteur et le moteur.
pub fn installed(state: &AppState) -> Option<(Installed, Installed)> {
    Some((READER.installed(&state.data_dir)?, ENGINE.installed(&state.data_dir)?))
}

/// Le processus est-il prêt à lire tout de suite ?
pub fn warm() -> bool {
    lock().loaded.is_some()
}

/// Le processus démarre : il sera prêt dans un instant.
pub fn loading() -> bool {
    PRELOADING.load(std::sync::atomic::Ordering::Acquire)
}

static PRELOADING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn watch_idle(presence: Arc<dyn Presence>) {
    static WATCHING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if WATCHING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(30));
        // Pendant une conversation vocale, la phrase suivante peut venir à tout moment : il reste prêt.
        let talking = presence.in_live_conversation() || presence.presenting();
        let mut current = lock();
        if current.loaded.is_none() {
            WATCHING.store(false, std::sync::atomic::Ordering::SeqCst);
            return;
        }
        if talking {
            current.last_use = Some(Instant::now());
            continue;
        }
        if current.last_use.is_none_or(|used| used.elapsed() >= IDLE) {
            log::info!("Décisions apprises : processus arrêté après {} min sans usage", IDLE.as_secs() / 60);
            current.loaded = None;
            WATCHING.store(false, std::sync::atomic::Ordering::SeqCst);
            return;
        }
    });
}

fn worker(state: &AppState, cpu_only: bool) -> AppResult<Arc<Process>> {
    let reuse = |current: &ModelState| current.loaded.as_ref().filter(|(_, cpu)| *cpu || !cpu_only).map(|(worker, _)| worker.clone());
    if let Some(worker) = reuse(&lock()) {
        return Ok(worker);
    }
    let _start = starting();
    if let Some(worker) = reuse(&lock()) {
        return Ok(worker);
    }
    lock().loaded = None;
    let (reader, engine) = installed(state).ok_or_else(missing_model)?;
    let exe = compute_process::own_program().map_err(model_error)?;
    let gguf = reader.dir.join(READER.files[0]);
    let mode = if cpu_only { "cpu" } else { "gpu" };
    let started = Instant::now();
    match Process::start(&exe, &[WORKER_FLAG, mode, &gguf.to_string_lossy()], &engine.dir) {
        Ok(worker) => {
            log::info!("Décisions apprises : processus prêt en {} ms", started.elapsed().as_millis());
            let worker = Arc::new(worker);
            let mut current = lock();
            current.damaged = None;
            current.loaded = Some((worker.clone(), cpu_only));
            current.last_use = Some(Instant::now());
            drop(current);
            watch_idle(state.port::<dyn Presence>());
            Ok(worker)
        }
        Err(failure) => {
            let detail = failure.into_error().message;
            let error = model_error(unsupported(&ENGINE, &engine, &detail));
            lock().damaged = Some(error.message.clone());
            Err(error)
        }
    }
}

/// Lit un texte pour une question. Sur la carte graphique d’abord ; si elle tombe, une fois sur le processeur seul.
/// Bloquant : jamais sur le fil de la fenêtre ni dans le moteur asynchrone.
pub fn read(state: &AppState, text: &str, question: &Question) -> AppResult<Read> {
    #[cfg(test)]
    if let Some(read) = tests::fake_read(state, text, question) {
        return read;
    }
    // Sans faux, les tests n’ont jamais le modèle, même si cet ordinateur l’a.
    if cfg!(test) {
        return Err(missing_model());
    }
    let args = json!({ "text": text, "question": Asked::of(question) });
    let mut cpu_only = !reader::available();
    for attempt in 0..2 {
        let worker = worker(state, cpu_only)?;
        lock().last_use = Some(Instant::now());
        let result = worker.call_for(&args, REPLY_TIMEOUT);
        lock().last_use = Some(Instant::now());
        match result {
            Ok(reply) => return read_of(&reply).map_err(model_error),
            Err(failure) => {
                let mut current = lock();
                if current.loaded.as_ref().is_some_and(|(loaded, _)| Arc::ptr_eq(loaded, &worker)) {
                    current.loaded = None;
                }
                drop(current);
                let reason = match &failure {
                    Stopped::Crashed(reason) => reason.clone(),
                    Stopped::Refused(error) => error.message.clone(),
                };
                if attempt == 1 || cpu_only {
                    return Err(model_error(reason));
                }
                log::warn!("Décisions apprises : {reason} ; relance sur le processeur");
                cpu_only = true;
            }
        }
    }
    Err(model_error("lecture impossible"))
}

/// Charge le processus en arrière-plan (la pastille s’ouvre : la première demande n’attendra pas). Sans effet si le
/// modèle manque ou s’il est déjà chargé.
pub fn preload(state: &Arc<AppState>) {
    use std::sync::atomic::Ordering;
    if cfg!(test) || warm() || installed(state).is_none() || lock().damaged.is_some() || PRELOADING.swap(true, Ordering::AcqRel) {
        return;
    }
    let state = state.clone();
    let spawned = std::thread::Builder::new().name("learned-preload".into()).spawn(move || {
        if let Err(error) = worker(&state, !reader::available()) {
            log::warn!("{}", error.message);
        }
        PRELOADING.store(false, Ordering::Release);
    });
    if spawned.is_err() {
        PRELOADING.store(false, Ordering::Release);
    }
}

pub fn status(state: &AppState) -> Value {
    let current = lock();
    let installed = installed(state);
    let status = if current.downloading.is_some() {
        "downloading"
    } else if current.damaged.is_some() {
        "damaged"
    } else if installed.is_some() {
        "ready"
    } else {
        "missing"
    };
    json!({
        "model": "laya-0.5",
        "sizeMb": MODEL_SIZE_MB,
        "status": status,
        "loaded": current.loaded.is_some(),
        "received": current.downloading.map(|(received, _)| received),
        "total": current.downloading.map(|(_, total)| total),
        "error": current.error,
        "damaged": current.damaged,
        "revision": installed.as_ref().map(|(reader, engine)| format!("{} + {}", short_revision(&reader.revision), short_revision(&engine.revision))),
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub type Fake = Arc<dyn Fn(&str, &Question) -> AppResult<Read> + Send + Sync>;

    fn fakes() -> std::sync::MutexGuard<'static, std::collections::HashMap<std::path::PathBuf, Fake>> {
        static FAKES: OnceLock<Mutex<std::collections::HashMap<std::path::PathBuf, Fake>>> = OnceLock::new();
        FAKES.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Remplace le processus pour les tests de cet état d’Alfred (un dossier de données par test).
    pub fn set_fake(state: &AppState, read: Fake) {
        fakes().insert(state.data_dir.clone(), read);
    }

    pub fn fake_read(state: &AppState, text: &str, question: &Question) -> Option<AppResult<Read>> {
        let read = fakes().get(&state.data_dir).cloned()?;
        Some(read(text, question))
    }

    #[test]
    fn features_travel_as_base64_without_loss() {
        let values = vec![0.0, -1.5, f32::MIN_POSITIVE, 3.25e7];
        assert_eq!(decode_f32(&encode_f32(&values)).unwrap(), values);
        assert!(decode_f32("AAA=").is_err());
    }

    #[test]
    fn without_the_model_the_status_says_missing() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        if installed(&state).is_none() {
            assert_eq!(status(&state)["status"], "missing");
        }
    }
}
