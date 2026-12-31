//! Décisions locales : un modèle de décision (Laya multilingue, de Convai Innovations, Apache-2.0) lit un texte et
//! répond à des questions typées — un choix parmi des options, un niveau sur une échelle, un oui ou un non — avec la
//! probabilité de chaque réponse. Il ne génère pas de texte : une seule passe, sur cet ordinateur, sans service ni
//! Python. Les pages et les fonctions l’appellent par `ai.decide`.
//!
//! Le modèle (`convaiinnovations/laya-multilingual`, encodeur mmBERT-base et tête de décision, 647 Mo) se
//! télécharge une fois, quand l’utilisateur l’accepte dans Réglages › Modèles, dans le cache Hugging Face (voir
//! `model_files`).
//! Il tourne en Rust par candle et reproduit le paquet Python `laya` 0.4.35 : même gabarit d’entrée
//! (`[CLS] <type> question: … [SEP] [MASK] option … [SEP] texte [SEP]`), mêmes budgets de jetons, même décodage
//! (température, probabilités, confiance). `decisions_golden.json` garde ses réponses sur douze cas.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{json, Value};

use crate::ai::adapters::compute_process::{self, Process, Stopped};
use crate::ai::adapters::decision_files;
use crate::ai::model_files::{short_revision, unsupported, Installed, ModelSpec};
use crate::kernel::error::{opt_arg, AppError, AppResult};
use crate::kernel::state::AppState;

mod answers;
mod laya;
mod questions;
mod service;
#[cfg(test)]
mod tests;

use answers::{result_json, Answer};
use laya::Laya;
pub(in crate::ai) use laya::{AgentConfig, EncoderConfig, Network, NetworkFailure};
use questions::{criterion, parse_request, python_json, Kind, Question, Request};
use service::{decide_with_service, provider};

const MODEL: &str = "convaiinnovations/laya-multilingual";
const MODEL_DIR: &str = "laya-multilingual";
/// Le modèle, à la dernière révision annoncée par la source (voir `model_files`).
const SPEC: ModelSpec = ModelSpec {
    repo: MODEL,
    legacy_dir: MODEL_DIR,
    // Révision que figeaient les versions précédentes d’Alfred (celle du Laya déjà téléchargé dans l’ancien dossier).
    legacy_revision: "92d22143468d8af669dc1a5a0480a2b21b4fe56e",
    files: &["encoder/config.json", "rl_agent_config.json", "tokenizer/tokenizer.json", "model.safetensors"],
};
/// Taille annoncée à l’utilisateur avant le téléchargement, en Mo de 1 024 Ko comme le reste des Réglages
/// (678 201 112 octets en tout).
pub const MODEL_SIZE_MB: u64 = 647;
const MODEL_BYTES: u64 = 678_201_112;
/// Longueur d’une option, en jetons (comme `build_head`).
const OPTION_TOKENS: usize = 48;
const MAX_OPTIONS: usize = 50;
const MAX_QUESTIONS: usize = 20;

fn model_error(error: impl std::fmt::Display) -> AppError {
    AppError::new(format!("Modèle de décision : {error}"))
}

// ---------------------------------------------------------------------------------------------------------------
// État du modèle
// ---------------------------------------------------------------------------------------------------------------

#[derive(Default)]
struct ModelState {
    loaded: Option<Arc<Engine>>,
    downloading: Option<(u64, u64)>,
    /// Échec du dernier téléchargement.
    error: Option<String>,
    /// Modèle installé qu’Alfred n’a pas pu charger (format non pris en charge, fichier illisible).
    damaged: Option<String>,
}

fn model_state() -> &'static Mutex<ModelState> {
    static STATE: OnceLock<Mutex<ModelState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(ModelState::default()))
}

fn lock() -> AppResult<std::sync::MutexGuard<'static, ModelState>> {
    model_state().lock().map_err(|_| model_error("indisponible"))
}

fn installed(state: &AppState) -> Option<Installed> {
    SPEC.installed(&state.data_dir)
}

/// Charge le modèle installé. Un échec veut dire que cette révision a changé de format (configuration, noms de
/// tenseurs) : l’erreur le dit, avec ce qui manque. Les fichiers ont été vérifiés au téléchargement.
fn load_installed(installed: &Installed, cpu_only: bool) -> AppResult<Laya> {
    Laya::load(&installed.dir, cpu_only).map_err(|error| {
        let detail = error.message.trim_start_matches("Modèle de décision : ").to_string();
        model_error(unsupported(&SPEC, installed, &detail))
    })
}

/// Où calculer sous Windows : 0, le processus sur la carte graphique ; 1, le processus sur le processeur ; 2, dans Alfred
/// avec candle. Monte d’un cran à chaque panne, jusqu’au prochain lancement d’Alfred.
static FALLBACK: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

fn fall_back(reason: &str) {
    let level = FALLBACK.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    log::warn!("Décisions : {reason} ; calcul {}", if level == 0 { "sur le processeur" } else { "dans Alfred" });
}

/// Là où Laya calcule.
enum Engine {
    /// Dans Alfred, avec candle : Metal sur Mac, le processeur ailleurs.
    Local(Box<Laya>),
    /// Dans son processus, avec ggml (Windows) : une panne du pilote ne ferme pas Alfred.
    Worker(Process),
}

impl Engine {
    fn start(installed: &Installed) -> AppResult<Self> {
        while cfg!(all(windows, target_arch = "x86_64")) {
            let mode = match FALLBACK.load(std::sync::atomic::Ordering::SeqCst) {
                0 => "gpu",
                1 => "cpu",
                _ => break,
            };
            let launch = compute_process::own_program().map_err(|error| Stopped::Crashed(error.to_string())).and_then(|exe| Process::start(&exe, &[WORKER_FLAG, mode], &installed.dir));
            match launch {
                Ok(worker) => return Ok(Engine::Worker(worker)),
                Err(failure) => fall_back(&failure.into_error().message),
            }
        }
        Ok(Engine::Local(Box::new(load_installed(installed, false)?)))
    }

    /// `args` : la demande telle que reçue ; `request`, la même, lue.
    fn decide(&self, args: &Value, request: &Request) -> Result<Value, Stopped> {
        match self {
            Engine::Local(laya) => laya.decide(request).map(|answers| result_json(request, &answers)).map_err(compute_process::refused),
            Engine::Worker(worker) => worker.call(args),
        }
    }
}

/// Premier argument qui fait de l’exécutable le processus des décisions ; suivent `gpu` ou `cpu` et le dossier du modèle.
pub const WORKER_FLAG: &str = "--decide-worker";
/// Le processus des décisions, jusqu’à la fin de son entrée. Sans carte graphique, ggml calcule sur le processeur, cinq fois
/// plus vite que candle.
#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
pub fn worker_main(args: Vec<std::ffi::OsString>) -> i32 {
    let [mode, dir] = &args[..] else { return 2 };
    compute_process::serve(
        || {
            let laya = Laya::load_ggml(Path::new(dir), mode == "cpu")?;
            // Une décision à blanc : la carte y prépare ses programmes, et un pilote qui ne va pas se voit.
            let request = parse_request(&json!({ "text": "Bonjour", "type": "yesno", "question": "Est-ce une salutation ?" }))?;
            laya.decide(&request)?;
            let device = laya.network.device();
            Ok((laya, device))
        },
        |laya, args| {
            let request = parse_request(args)?;
            Ok(result_json(&request, &laya.decide(&request)?))
        },
    )
}

#[cfg(not(any(target_os = "macos", all(windows, target_arch = "x86_64"))))]
pub fn worker_main(_args: Vec<std::ffi::OsString>) -> i32 {
    println!("{}", json!({ "error": "moteur absent de cet ordinateur" }));
    1
}

/// Le tour du modèle : un seul chargement et une seule décision à la fois. Les appels simultanés attendent leur tour,
/// chacun dans son thread bloquant (jamais celui de la fenêtre ni le moteur asynchrone), au lieu de charger chacun
/// 647 Mo ou de se disputer le calcul.
fn turn() -> std::sync::MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn missing_model() -> AppError {
    AppError::new("Les décisions locales ne sont pas encore installées : l’utilisateur télécharge leur modèle dans Réglages › Modèles › Voir, entendre, chercher.")
}

/// Le modèle chargé ; une erreur claire s’il manque ou s’il est abîmé.
fn model(state: &AppState) -> AppResult<Arc<Engine>> {
    if let Some(loaded) = lock()?.loaded.clone() {
        return Ok(loaded);
    }
    let Some(installed) = installed(state) else {
        return Err(missing_model());
    };
    match Engine::start(&installed) {
        Ok(model) => {
            let model = Arc::new(model);
            let mut current = lock()?;
            current.damaged = None;
            current.loaded = Some(model.clone());
            Ok(model)
        }
        Err(error) => {
            lock()?.damaged = Some(error.message.clone());
            state.emit("decisions:changed", Value::Null);
            Err(error)
        }
    }
}

/// Le code du module demande-t-il des décisions (`ai.decide` dans une page, une fonction ou une librairie) ?
fn uses_decisions(dir: &Path) -> bool {
    const CODE: [&str; 8] = ["ts", "tsx", "js", "jsx", "mjs", "py", "sh", "ps1"];
    decision_files::some_code_mentions(dir, 4, &CODE, "node_modules", 1024 * 1024, "decide")
}

/// Quand s’ouvre une page d’un module qui demande des décisions : le modèle se charge en arrière-plan et fait une
/// décision à blanc (le calcul sur Metal y prépare ses programmes), si bien que la première vraie décision n’attend
/// pas. Sans effet si le modèle n’est pas installé ou déjà chargé ; jamais sur le thread de l’appelant.
pub fn warm_for_module(state: &Arc<AppState>, module_dir: PathBuf) {
    static WARMING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    use std::sync::atomic::Ordering;
    let ready = model_state().lock().is_ok_and(|current| current.loaded.is_some() || current.damaged.is_some() || current.downloading.is_some());
    if ready || installed(state).is_none() || WARMING.swap(true, Ordering::AcqRel) {
        return;
    }
    let state = state.clone();
    let spawned = std::thread::Builder::new().name("decisions-warm".into()).spawn(move || {
        if uses_decisions(&module_dir) {
            let _turn = turn();
            if let Ok(model) = model(&state) {
                if let Ok(request) = parse_request(&json!({ "text": "Bonjour", "type": "yesno", "question": "Est-ce une salutation ?" })) {
                    let _ = model.decide(&json!({ "text": "Bonjour", "type": "yesno", "question": "Est-ce une salutation ?" }), &request);
                }
            }
        }
        WARMING.store(false, Ordering::Release);
    });
    if spawned.is_err() {
        WARMING.store(false, Ordering::Release);
    }
}

pub fn model_status(state: &AppState) -> Value {
    let current = model_state().lock().ok();
    let downloading = current.as_ref().and_then(|current| current.downloading);
    let error = current.as_ref().and_then(|current| current.error.clone());
    let damaged = current.as_ref().and_then(|current| current.damaged.clone());
    let loaded = current.as_ref().is_some_and(|current| current.loaded.is_some());
    let status = if downloading.is_some() {
        "downloading"
    } else if loaded {
        "ready"
    } else if damaged.is_some() {
        "damaged"
    } else if installed(state).is_some() {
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
        "error": error,
        "damaged": damaged,
        "revision": installed(state).map(|installed| short_revision(&installed.revision)),
    })
}

/// Télécharge la dernière révision du modèle depuis la source des modèles (Hugging Face ou un miroir), fichier par
/// fichier, en vérifiant chacun avec l’empreinte ou la taille que la source annonce.
pub fn download(state: Arc<AppState>) -> AppResult<()> {
    {
        let mut current = lock()?;
        if current.downloading.is_some() {
            return Ok(());
        }
        current.downloading = Some((0, MODEL_BYTES));
        current.error = None;
    }
    crate::kernel::blocking::spawn(async move {
        let notified = std::sync::atomic::AtomicU64::new(0);
        let notifier = state.clone();
        let result = crate::ai::model_files::fetch(&SPEC, &state, MODEL_BYTES, model_error, move |received, total| {
            if let Ok(mut current) = model_state().lock() {
                current.downloading = Some((received, total));
            }
            if received >= notified.load(std::sync::atomic::Ordering::Relaxed) + 8 * 1024 * 1024 {
                notified.store(received, std::sync::atomic::Ordering::Relaxed);
                notifier.emit("decisions:changed", Value::Null);
            }
        })
        .await;
        if let Ok(mut current) = model_state().lock() {
            current.downloading = None;
            current.error = result.as_ref().err().map(|error| error.message.clone());
            if result.is_ok() {
                // La révision téléchargée sera chargée au prochain usage.
                current.damaged = None;
                current.loaded = None;
            }
        }
        state.emit("decisions:changed", Value::Null);
    });
    Ok(())
}

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    match command {
        "decisions.model" => Some(Ok(model_status(state))),
        "decisions.download" => Some(download(state.clone()).map(|()| model_status(state))),
        "frame.ai.decide" => {
            let state = state.clone();
            let args = args.clone();
            let result = tokio::task::spawn_blocking(move || -> AppResult<Value> {
                // Le sujet (page ou fonction) est vérifié par le pont ; la décision ne lit rien de l’espace.
                let subject: Option<crate::accounts::api::Subject> = opt_arg(&args, "subject")?;
                // Une décision apprise (AP-91) : le même service que les agents et la pastille, jamais un second chemin.
                if args.get("decision").is_some_and(|decision| !decision.is_null()) {
                    return crate::ai::learned::decide_command(&state, &args);
                }
                let request = parse_request(&args)?;
                // Un service (le sien, celui d’Alfred, celui du module) décide à la place du modèle local.
                if let Some(remote) = provider(&state, subject.as_ref().map(|subject| subject.module.as_str()))? {
                    return decide_with_service(&remote, &request);
                }
                let _turn = turn();
                let model = model(&state)?;
                match model.decide(&args, &request) {
                    // Le processus de calcul est tombé : la décision est refaite au cran suivant.
                    Err(Stopped::Crashed(reason)) => {
                        fall_back(&reason);
                        lock()?.loaded = None;
                        self::model(&state)?.decide(&args, &request).map_err(Stopped::into_error)
                    }
                    other => other.map_err(Stopped::into_error),
                }
            })
            .await
            .unwrap_or_else(|_| Err(AppError::new("La décision a échoué.")));
            Some(result)
        }
        _ => None,
    }
}
