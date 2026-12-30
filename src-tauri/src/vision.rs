//! Compréhension des images : décrire une image, répondre à une question sur une photo, un schéma, un graphique ou une
//! capture d’écran. Deux moteurs, au choix de l’utilisateur :
//!
//! - **sur cet ordinateur** : un modèle Qwen-VL au format GGUF (modèle de langue et projecteur d’images, `mmproj`),
//!   calculé par llama.cpp et libmtmd (`crates/llamavl-sys`) sur la carte graphique (Metal, Vulkan) ou le processeur,
//!   dans un processus à part (`--vision-worker`) lancé à la demande et arrêté après [`IDLE`] sans usage. Le modèle se
//!   télécharge comme les autres (`model_files.rs` : même source, même cache, même vérification), avec l’accord de
//!   l’utilisateur, dans Réglages › Modèles ;
//! - **sur un service** compatible OpenAI (`POST {adresse}/chat/completions`, image en data URI) : vLLM, Ollama,
//!   LM Studio, OpenRouter, ou le service IA fourni avec Alfred. Le choix et l’adresse viennent des capacités d’IA
//!   (`ai_providers.rs`, capacité `vision`), qui envoient la requête.
//!
//! Le choix est isolé derrière [`VisionBackend`].
//!
//! Les descriptions sont gardées par empreinte de l’image et par modèle (`<données d’Alfred>/cache/vision`) : une
//! image déjà décrite ne l’est pas deux fois.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde_json::{json, Value};

use crate::ai::api::{short_revision, unsupported, Capability, ChatMessage, ChatOptions, Engines, Inference, Installed, LocalModels, ModelSpec, Provider, RemoteProvider};
use crate::compute_worker::{Failure, Worker};
use crate::error::{arg, opt_arg, AppError, AppResult};
use crate::state::AppState;

// ---------------------------------------------------------------------------------------------------------------
// Modèles
// ---------------------------------------------------------------------------------------------------------------

/// Un modèle local : un dépôt Hugging Face, son modèle de langue et son projecteur d’images.
pub struct Level {
    pub id: &'static str,
    pub label: &'static str,
    spec: ModelSpec,
    model_file: &'static str,
    mmproj_file: &'static str,
    /// Taille des deux fichiers, en octets.
    bytes: u64,
    pub license: &'static str,
    /// Licence qui interdit l’usage commercial : dit à côté du modèle.
    pub non_commercial: bool,
    pub summary: &'static str,
}

/// Les modèles proposés, le conseillé d’abord. Changer de modèle par défaut : [`DEFAULT_LEVEL`].
pub const LEVELS: [Level; 3] = [
    Level {
        id: "qwen3-vl-4b",
        label: "Qwen3-VL 4B",
        spec: ModelSpec {
            repo: "Qwen/Qwen3-VL-4B-Instruct-GGUF",
            legacy_dir: "Qwen3-VL-4B-Instruct-GGUF",
            legacy_revision: "1cd86afb9a95c410a6038ab3b40d8b578c892266",
            files: &["Qwen3VL-4B-Instruct-Q4_K_M.gguf", "mmproj-Qwen3VL-4B-Instruct-F16.gguf"],
        },
        model_file: "Qwen3VL-4B-Instruct-Q4_K_M.gguf",
        mmproj_file: "mmproj-Qwen3VL-4B-Instruct-F16.gguf",
        bytes: 2_497_281_664 + 836_180_256,
        license: "Apache 2.0",
        non_commercial: false,
        summary: crate::i18n::fr("Le plus récent : lit bien le texte, les schémas et les captures d’écran."),
    },
    Level {
        id: "qwen2.5-vl-7b",
        label: "Qwen2.5-VL 7B",
        spec: ModelSpec {
            repo: "ggml-org/Qwen2.5-VL-7B-Instruct-GGUF",
            legacy_dir: "Qwen2.5-VL-7B-Instruct-GGUF",
            legacy_revision: "508edd0afaa66bb9e9f40587acc2184f02daf1f6",
            files: &["Qwen2.5-VL-7B-Instruct-Q4_K_M.gguf", "mmproj-Qwen2.5-VL-7B-Instruct-f16.gguf"],
        },
        model_file: "Qwen2.5-VL-7B-Instruct-Q4_K_M.gguf",
        mmproj_file: "mmproj-Qwen2.5-VL-7B-Instruct-f16.gguf",
        bytes: 4_683_072_032 + 1_354_162_912,
        license: "Apache 2.0",
        non_commercial: false,
        summary: crate::i18n::fr("Plus gros et plus lent ; demande 8 Go de mémoire libre."),
    },
    Level {
        id: "qwen2.5-vl-3b",
        label: "Qwen2.5-VL 3B",
        spec: ModelSpec {
            repo: "ggml-org/Qwen2.5-VL-3B-Instruct-GGUF",
            legacy_dir: "Qwen2.5-VL-3B-Instruct-GGUF",
            legacy_revision: "5037fcf163dd95d1e41d1974465f0898ed108ca2",
            files: &["Qwen2.5-VL-3B-Instruct-Q4_K_M.gguf", "mmproj-Qwen2.5-VL-3B-Instruct-f16.gguf"],
        },
        model_file: "Qwen2.5-VL-3B-Instruct-Q4_K_M.gguf",
        mmproj_file: "mmproj-Qwen2.5-VL-3B-Instruct-f16.gguf",
        bytes: 1_929_901_056 + 1_338_428_128,
        license: "Qwen Research (usage non commercial)",
        non_commercial: true,
        summary: crate::i18n::fr("Le plus léger. Sa licence interdit l’usage commercial."),
    },
];

/// Le modèle conseillé, et celui que prend la première image quand aucun n’est choisi.
pub const DEFAULT_LEVEL: &str = "qwen3-vl-4b";

/// Réglage du modèle choisi, dans la base d’Alfred.
const LEVEL_SETTING: &str = "vision.level";

pub fn level(id: &str) -> AppResult<&'static Level> {
    LEVELS.iter().find(|level| level.id == id).ok_or_else(|| AppError::new(format!("Modèle de compréhension des images inconnu : {id}")))
}

fn mb(bytes: u64) -> u64 {
    bytes.div_ceil(1024 * 1024)
}

fn model_error(error: impl std::fmt::Display) -> AppError {
    AppError::new(format!("Compréhension des images : {error}"))
}

pub fn missing_model() -> AppError {
    AppError::new(
        "La compréhension des images n’est pas installée : l’utilisateur télécharge un modèle dans Réglages › Modèles › Voir, entendre, chercher, ou y indique un service distant.",
    )
}

fn installed_level(level: &Level, data_dir: &Path, hub_cache: Option<&Path>) -> Option<Installed> {
    match hub_cache {
        Some(cache) => level.spec.installed_in(data_dir, cache),
        None => level.spec.installed(data_dir),
    }
}

fn chosen_setting(state: &AppState) -> Option<String> {
    let db = state.app_db.lock().ok()?;
    crate::app_db::get_setting(&db, LEVEL_SETTING).ok().flatten().and_then(|value| value.as_str().map(str::to_string))
}

/// Le modèle choisi et installé : le réglage s’il est installé, sinon le premier installé de la liste. `chosen` vaut
/// `Some(None)` quand l’utilisateur a supprimé le modèle choisi sans en prendre un autre.
fn current_in(chosen: Option<&str>, data_dir: &Path, hub_cache: Option<&Path>) -> Option<(&'static Level, Installed)> {
    if let Some(id) = chosen {
        let level = level(id).ok()?;
        return installed_level(level, data_dir, hub_cache).map(|installed| (level, installed));
    }
    LEVELS.iter().find_map(|level| installed_level(level, data_dir, hub_cache).map(|installed| (level, installed)))
}

fn current(state: &AppState) -> Option<(&'static Level, Installed)> {
    current_in(chosen_setting(state).as_deref(), &state.data_dir, None)
}

// ---------------------------------------------------------------------------------------------------------------
// Moteur : local ou distant
// ---------------------------------------------------------------------------------------------------------------

/// Où se calcule la compréhension des images.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VisionBackend {
    Local(&'static str),
    /// Un service compatible OpenAI : celui de l’utilisateur, du module, ou le service IA d’Alfred.
    Remote(RemoteProvider),
}

impl VisionBackend {
    /// Ce qui distingue une description d’une autre : le modèle local, ou l’hôte et le modèle distants.
    pub fn id(&self) -> String {
        match self {
            VisionBackend::Local(level) => format!("local:{level}"),
            VisionBackend::Remote(remote) => remote.id(),
        }
    }

    pub fn label(&self) -> String {
        match self {
            VisionBackend::Local(id) => level(id).map_or_else(|_| id.to_string(), |level| level.label.to_string()),
            VisionBackend::Remote(remote) => format!("{} ({})", remote.model, remote.host()),
        }
    }
}

fn local_backend(state: &AppState) -> Option<VisionBackend> {
    available().then(|| current(state)).flatten().map(|(level, _)| VisionBackend::Local(level.id))
}

/// Le moteur réglé, pour Alfred (`None`) ou pour un module : le service choisi s’il y en a un, sinon le modèle local
/// installé. Rien : `None` pour Alfred, l’erreur « à configurer » des capacités d’IA pour un module. À appeler hors
/// d’un fil asynchrone : la clé est lue au trousseau.
pub fn backend_blocking(state: &AppState, module: Option<&str>) -> AppResult<Option<VisionBackend>> {
    let provider = match module {
        Some(module) => Some(state.port::<dyn Engines>().resolve_for_module_blocking(state, module, Capability::Vision)?),
        None => Some(state.port::<dyn Engines>().resolve_blocking(state, Capability::Vision)?),
    };
    if let Some(remote) = provider.as_ref().and_then(Provider::remote) {
        return Ok(Some(VisionBackend::Remote(remote.clone())));
    }
    match (local_backend(state), module) {
        (Some(local), _) => Ok(Some(local)),
        (None, Some(module)) => Err(crate::ai::api::setup_needed(module, Capability::Vision)),
        (None, None) => Ok(None),
    }
}

fn is_setup_needed(error: &AppError) -> bool {
    error.detail.as_ref().is_some_and(|detail| detail["code"] == "ai-setup")
}

/// Le moteur local existe sur ce système (Mac, Windows x64).
pub fn available() -> bool {
    llamavl_sys::available()
}

// ---------------------------------------------------------------------------------------------------------------
// Processus local
// ---------------------------------------------------------------------------------------------------------------

/// Premier argument qui fait de l’exécutable le processus de compréhension des images ; suivent `gpu` ou `cpu`, le
/// nom du modèle, celui du projecteur, puis le dossier où ils sont.
pub const WORKER_FLAG: &str = "--vision-worker";

/// Plus grand côté d’une image donnée au modèle : au-delà, elle est réduite (le modèle plafonne de toute façon ses
/// jetons d’image).
const MAX_SIDE: u32 = 1_536;
/// Jetons d’une image, au plus : assez pour lire une capture d’écran, sans y passer une minute sur le processeur.
const IMAGE_MAX_TOKENS: i32 = 1_280;
const CONTEXT: i32 = 4_096;
const MAX_ANSWER_TOKENS: i32 = 700;
/// Une réponse sur la carte graphique prend quelques secondes ; sur le processeur, jusqu’à quelques minutes.
const REPLY_TIMEOUT: Duration = Duration::from_secs(300);
/// Sans usage pendant ce temps, le processus s’arrête et rend sa mémoire (2 à 6 Go).
pub const IDLE: Duration = Duration::from_secs(300);

/// Décode une image en tenant compte de son orientation EXIF, et la réduit à [`MAX_SIDE`].
fn decode_image(bytes: &[u8]) -> AppResult<image::RgbImage> {
    use image::ImageDecoder;
    let unreadable = |error: &dyn std::fmt::Display| AppError::new(format!("Cette image est illisible : {error}"));
    let mut decoder = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| unreadable(&error))?
        .into_decoder()
        .map_err(|error| unreadable(&error))?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut image = image::DynamicImage::from_decoder(decoder).map_err(|error| unreadable(&error))?;
    image.apply_orientation(orientation);
    if image.width().max(image.height()) > MAX_SIDE {
        image = image.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Triangle);
    }
    Ok(image.to_rgb8())
}

struct Engine(Mutex<llamavl_sys::Vision>);

fn answer(engine: &Engine, args: &Value) -> AppResult<Value> {
    let data = args["image"].as_str().ok_or_else(|| AppError::new("Image manquante."))?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| AppError::new("Image mal transmise."))?;
    let image = match decode_image(&bytes) {
        Ok(image) => image,
        // Une image illisible est une réponse, pas une panne du moteur.
        Err(error) => return Ok(json!({ "error": error.message })),
    };
    let question = args["question"].as_str().unwrap_or_default();
    let system = args["system"].as_str();
    let max_tokens = args["maxTokens"].as_i64().map_or(MAX_ANSWER_TOKENS, |max| max.clamp(16, 2_000) as i32);
    let start = Instant::now();
    let mut vision = engine.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let reply = vision.ask(image.as_raw(), image.width(), image.height(), system, question, max_tokens).map_err(AppError::new)?;
    Ok(json!({
        "text": reply.text.trim(),
        "imageTokens": reply.image_tokens,
        "answerTokens": reply.answer_tokens,
        "seconds": (start.elapsed().as_secs_f64() * 100.0).round() / 100.0,
    }))
}

/// Le processus de compréhension des images, jusqu’à la fin de son entrée.
pub fn worker_main(args: Vec<std::ffi::OsString>) -> i32 {
    let [mode, model, mmproj, dir] = &args[..] else { return 2 };
    let cpu_only = mode == "cpu";
    let dir = Path::new(dir);
    let (model, mmproj) = (dir.join(model), dir.join(mmproj));
    crate::compute_worker::serve(
        || {
            let threads = (std::thread::available_parallelism().map_or(4, std::num::NonZeroUsize::get) / 2).clamp(2, 8) as i32;
            let options = llamavl_sys::Options { cpu_only, threads, context: CONTEXT, image_max_tokens: IMAGE_MAX_TOKENS };
            let vision = llamavl_sys::Vision::load(&model, &mmproj, options).map_err(AppError::new)?;
            let device = match vision.device().as_str() {
                "CPU" => "processeur".to_string(),
                gpu => gpu.to_string(),
            };
            Ok((Engine(Mutex::new(vision)), device))
        },
        answer,
    )
}

// ---------------------------------------------------------------------------------------------------------------
// État du modèle local, dans Alfred
// ---------------------------------------------------------------------------------------------------------------

#[derive(Default)]
struct ModelState {
    /// Le processus, le modèle qu’il a chargé, et s’il calcule sur le processeur seul.
    loaded: Option<(Arc<Worker>, &'static str, bool)>,
    last_use: Option<Instant>,
    /// Téléchargement en cours : modèle, reçu, total.
    downloading: Option<(&'static str, u64, u64)>,
    /// Échec du dernier téléchargement : modèle, message.
    error: Option<(&'static str, String)>,
    /// Modèle installé qu’Alfred n’a pas pu charger.
    damaged: Option<(&'static str, String)>,
}

fn lock() -> std::sync::MutexGuard<'static, ModelState> {
    static STATE: OnceLock<Mutex<ModelState>> = OnceLock::new();
    STATE.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Un seul démarrage du processus à la fois.
fn starting() -> std::sync::MutexGuard<'static, ()> {
    static START: Mutex<()> = Mutex::new(());
    START.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Arrête le processus quand il n’a pas servi depuis [`IDLE`]. Un seul guetteur à la fois.
fn watch_idle() {
    static WATCHING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if WATCHING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| loop {
        std::thread::sleep(Duration::from_secs(30));
        let mut current = lock();
        if current.loaded.is_none() {
            WATCHING.store(false, std::sync::atomic::Ordering::SeqCst);
            return;
        }
        if current.last_use.is_none_or(|used| used.elapsed() >= IDLE) {
            log::info!("Compréhension des images : processus arrêté après {} min sans usage", IDLE.as_secs() / 60);
            current.loaded = None;
            WATCHING.store(false, std::sync::atomic::Ordering::SeqCst);
            return;
        }
    });
}

fn worker(state: &AppState, level: &'static Level, cpu_only: bool) -> AppResult<Arc<Worker>> {
    let reuse = |current: &ModelState| {
        current.loaded.as_ref().filter(|(_, id, cpu)| *id == level.id && (*cpu || !cpu_only)).map(|(worker, _, _)| worker.clone())
    };
    if let Some(worker) = reuse(&lock()) {
        return Ok(worker);
    }
    let _start = starting();
    if let Some(worker) = reuse(&lock()) {
        return Ok(worker);
    }
    // Un autre modèle (ou la carte graphique en panne) : l’ancien processus rend sa mémoire avant le chargement.
    lock().loaded = None;
    let installed = installed_level(level, &state.data_dir, None).ok_or_else(missing_model)?;
    let exe = std::env::current_exe().map_err(model_error)?;
    let mode = if cpu_only { "cpu" } else { "gpu" };
    match Worker::start(&exe, &[WORKER_FLAG, mode, level.model_file, level.mmproj_file], &installed.dir) {
        Ok(worker) => {
            let worker = Arc::new(worker);
            let mut current = lock();
            current.damaged = None;
            current.loaded = Some((worker.clone(), level.id, cpu_only));
            current.last_use = Some(Instant::now());
            drop(current);
            watch_idle();
            Ok(worker)
        }
        Err(failure) => {
            let detail = failure.into_error().message;
            let error = model_error(unsupported(&level.spec, &installed, &detail));
            lock().damaged = Some((level.id, error.message.clone()));
            state.emit("vision:changed", Value::Null);
            Err(error)
        }
    }
}

/// Une demande au processus. S’il tombe sur la carte graphique, il est relancé une fois sur le processeur seul.
fn call_local(state: &AppState, level: &'static Level, args: &Value) -> AppResult<Value> {
    let mut cpu_only = !available();
    for attempt in 0..2 {
        let worker = worker(state, level, cpu_only)?;
        lock().last_use = Some(Instant::now());
        let result = worker.call_for(args, REPLY_TIMEOUT);
        lock().last_use = Some(Instant::now());
        match result {
            Ok(mut reply) => {
                return match reply.get_mut("error").map(Value::take) {
                    Some(error) => Err(AppError::new(error.as_str().unwrap_or("Image illisible.").to_string())),
                    None => Ok(reply),
                };
            }
            Err(failure) => {
                // Arrêté, ou trop lent : le processus est abandonné (une réponse tardive ne doit pas servir à la suite).
                let mut current = lock();
                if current.loaded.as_ref().is_some_and(|(loaded, _, _)| Arc::ptr_eq(loaded, &worker)) {
                    current.loaded = None;
                }
                drop(current);
                if attempt == 1 || cpu_only {
                    return Err(model_error(failure.into_error().message));
                }
                log::warn!(
                    "Compréhension des images : {} ; relance sur le processeur",
                    match &failure {
                        Failure::Crashed(reason) => reason.clone(),
                        Failure::Refused(error) => error.message.clone(),
                    }
                );
                cpu_only = true;
            }
        }
    }
    Err(model_error("réponse impossible"))
}

// ---------------------------------------------------------------------------------------------------------------
// Service distant
// ---------------------------------------------------------------------------------------------------------------

fn image_mime(bytes: &[u8]) -> AppResult<&'static str> {
    match image::guess_format(bytes) {
        Ok(image::ImageFormat::Png) => Ok("image/png"),
        Ok(image::ImageFormat::Jpeg) => Ok("image/jpeg"),
        Ok(image::ImageFormat::WebP) => Ok("image/webp"),
        Ok(image::ImageFormat::Gif) => Ok("image/gif"),
        _ => Err(AppError::new("Le service reçoit une image PNG, JPEG, WebP ou GIF.")),
    }
}

/// Les messages envoyés au service : la consigne, puis la question et l’image.
fn remote_messages(bytes: &[u8], system: &str, question: &str) -> AppResult<Vec<ChatMessage>> {
    Ok(vec![ChatMessage::system(system), ChatMessage::user_with_image(question, image_mime(bytes)?, bytes.to_vec())])
}

// ---------------------------------------------------------------------------------------------------------------
// Décrire, répondre
// ---------------------------------------------------------------------------------------------------------------

const SYSTEM: &str = "Tu es l’assistant d’Alfred. Tu réponds en français, précisément, sans inventer ce que l’image ne montre pas.";
const DESCRIBE: &str = "Décris cette image en français, en 3 à 6 phrases : ce qu’elle montre (lieu, pièce, objets, personnes sans les identifier, couleurs), son type (photo, schéma, graphique, capture d’écran, document) et le texte lisible important. Termine par une ligne « Mots-clés : » suivie de 5 à 10 mots-clés séparés par des virgules.";
/// Change quand la consigne de description change : les descriptions gardées sont refaites.
const DESCRIBE_VERSION: u32 = 1;

/// Une réponse : son texte, le modèle qui l’a donnée, et ce qu’elle a coûté.
#[derive(Clone, Debug)]
pub struct Reply {
    pub text: String,
    pub model: String,
    pub seconds: f64,
}

fn ask_with(state: &AppState, backend: &VisionBackend, bytes: &[u8], system: &str, question: &str) -> AppResult<Reply> {
    let start = Instant::now();
    let text = match backend {
        VisionBackend::Local(id) => {
            let level = level(id)?;
            let args = json!({
                "image": base64::engine::general_purpose::STANDARD.encode(bytes),
                "system": system,
                "question": question,
                "maxTokens": MAX_ANSWER_TOKENS,
            });
            call_local(state, level, &args)?["text"].as_str().unwrap_or_default().to_string()
        }
        VisionBackend::Remote(remote) => {
            let messages = remote_messages(bytes, system, question)?;
            let options = ChatOptions { max_tokens: Some(MAX_ANSWER_TOKENS as u32), ..ChatOptions::default() };
            state.port::<dyn Inference>().chat_blocking(remote, &messages, options)?.trim().to_string()
        }
    };
    Ok(Reply { text, model: backend.label(), seconds: (start.elapsed().as_secs_f64() * 100.0).round() / 100.0 })
}

/// Répond à une question sur une image. Bloquant : à appeler dans `spawn_blocking`.
pub fn ask_blocking(state: &AppState, module: Option<&str>, bytes: &[u8], question: &str) -> AppResult<Reply> {
    let question = question.trim();
    if question.is_empty() {
        return Err(AppError::new("La question est vide."));
    }
    let backend = backend_blocking(state, module)?.ok_or_else(missing_model)?;
    ask_with(state, &backend, bytes, SYSTEM, question)
}

fn cache_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("cache").join("vision")
}

/// Nom du fichier d’une description : empreinte de l’image, et celle du modèle et de la consigne.
fn cache_file(data_dir: &Path, image_sha256: &str, backend: &VisionBackend) -> Option<PathBuf> {
    use sha2::Digest;
    if image_sha256.len() != 64 || !image_sha256.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let model = crate::hex::encode(&sha2::Sha256::digest(format!("{}|{DESCRIBE_VERSION}", backend.id()))[..6]);
    Some(cache_dir(data_dir).join(format!("{}-{model}.json", image_sha256.to_ascii_lowercase())))
}


fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    crate::hex::encode(&sha2::Sha256::digest(bytes))
}

/// Décrit une image, ou rend la description déjà faite par le même modèle. `sha256` : son empreinte, si on la
/// connaît (fichier d’un module). Bloquant.
pub fn describe_blocking(state: &AppState, module: Option<&str>, bytes: &[u8], sha256: Option<&str>) -> AppResult<(Reply, bool)> {
    let backend = backend_blocking(state, module)?.ok_or_else(missing_model)?;
    describe_with(state, &backend, bytes, sha256)
}

fn describe_with(state: &AppState, backend: &VisionBackend, bytes: &[u8], sha256: Option<&str>) -> AppResult<(Reply, bool)> {
    let sha = sha256.map_or_else(|| sha256_hex(bytes), str::to_string);
    let file = cache_file(&state.data_dir, &sha, backend);
    if let Some(kept) = file.as_ref().and_then(|file| std::fs::read_to_string(file).ok()).and_then(|text| serde_json::from_str::<Value>(&text).ok()) {
        if let Some(text) = kept["text"].as_str() {
            return Ok((Reply { text: text.to_string(), model: kept["model"].as_str().unwrap_or_default().to_string(), seconds: 0.0 }, true));
        }
    }
    let reply = ask_with(state, backend, bytes, SYSTEM, DESCRIBE)?;
    if let Some(file) = file {
        // Un cache qui ne s’écrit pas ne fait pas échouer la description.
        crate::best_effort::create_dir_all(&cache_dir(&state.data_dir));
        crate::best_effort::write(&file, json!({ "text": reply.text, "model": reply.model }).to_string());
    }
    Ok((reply, false))
}

/// La description d’une image, telle que `documents.extractText` s’en sert pour la rendre cherchable.
pub trait Describe {
    fn describe(&self, bytes: &[u8], sha256: &str) -> AppResult<String>;
}

/// La description par le moteur réglé pour un module.
pub struct Describer<'a> {
    state: &'a AppState,
    backend: VisionBackend,
}

impl Describe for Describer<'_> {
    fn describe(&self, bytes: &[u8], sha256: &str) -> AppResult<String> {
        describe_with(self.state, &self.backend, bytes, Some(sha256)).map(|(reply, _)| reply.text)
    }
}

/// La description des images pour `module`, si un moteur lui est réglé (bloquant : lit le trousseau). Rien de
/// réglé : `Ok(None)`. Un réglage illisible est une erreur, pas une absence.
pub fn describer<'a>(state: &'a AppState, module: &str) -> AppResult<Option<Describer<'a>>> {
    match backend_blocking(state, Some(module)) {
        Ok(backend) => Ok(backend.map(|backend| Describer { state, backend })),
        Err(error) if is_setup_needed(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

/// La description des images pour un agent (AP-14), hors de tout module : le moteur réglé pour Alfred.
pub fn describer_any(state: &AppState) -> AppResult<Option<Describer<'_>>> {
    match backend_blocking(state, None) {
        Ok(backend) => Ok(backend.map(|backend| Describer { state, backend })),
        Err(error) if is_setup_needed(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

fn reply_json(reply: &Reply, cached: Option<bool>) -> Value {
    let mut value = json!({ "text": reply.text, "model": reply.model, "seconds": reply.seconds });
    if let Some(cached) = cached {
        value["cached"] = json!(cached);
    }
    value
}

// ---------------------------------------------------------------------------------------------------------------
// Réglages
// ---------------------------------------------------------------------------------------------------------------

pub fn model_status(state: &AppState) -> Value {
    let chosen = chosen_setting(state);
    let current_level = current_in(chosen.as_deref(), &state.data_dir, None);
    let model = lock();
    let levels: Vec<Value> = LEVELS
        .iter()
        .map(|level| {
            let installed = installed_level(level, &state.data_dir, None);
            json!({
                "id": level.id,
                "label": level.label,
                "repo": level.spec.repo,
                "sizeMb": mb(level.bytes),
                "bytes": level.bytes,
                "license": level.license,
                "nonCommercial": level.non_commercial,
                "summary": level.summary,
                "installed": installed.is_some(),
                "revision": installed.map(|installed| short_revision(&installed.revision)),
            })
        })
        .collect();
    let status = if model.downloading.is_some() {
        "downloading"
    } else if model.damaged.as_ref().is_some_and(|(id, _)| current_level.as_ref().is_some_and(|(level, _)| level.id == *id)) {
        "damaged"
    } else if current_level.is_some() {
        "ready"
    } else {
        "missing"
    };
    json!({
        "available": available(),
        "status": status,
        "levels": levels,
        "current": current_level.map(|(level, _)| level.id),
        "recommended": DEFAULT_LEVEL,
        "downloading": model.downloading.map(|(level, received, total)| json!({ "level": level, "received": received, "total": total })),
        "error": model.error.as_ref().map(|(level, message)| json!({ "level": level, "message": message })),
        "damaged": model.damaged.as_ref().map(|(level, message)| json!({ "level": level, "message": message })),
        "loaded": model.loaded.as_ref().map(|(_, level, cpu)| json!({ "level": level, "cpu": cpu })),
    })
}

fn set_choice(state: &AppState, value: Value) -> AppResult<()> {
    let db = state.app_db()?;
    crate::app_db::set_setting(&db, LEVEL_SETTING, &value)
}

/// Télécharge un modèle depuis la source des modèles (Hugging Face ou un miroir), en vérifiant chaque fichier. Il
/// sert dès qu’il est là, sauf si l’utilisateur en a choisi un autre déjà installé.
pub fn download(state: Arc<AppState>, level: &'static Level) -> AppResult<()> {
    if !available() {
        return Err(AppError::new("La compréhension des images en local n’existe pas sur ce système : indiquez un service distant."));
    }
    {
        let mut current = lock();
        if current.downloading.is_some() {
            return Ok(());
        }
        current.downloading = Some((level.id, 0, level.bytes));
        current.error = None;
    }
    crate::blocking::spawn(async move {
        let notifier = state.clone();
        let notified = std::sync::atomic::AtomicU64::new(0);
        let id = level.id;
        let models = state.port::<dyn LocalModels>();
        let failed = |message: String| model_error(message);
        let progress = Box::new(move |received: u64, total: u64| {
            lock().downloading = Some((id, received, total.max(received)));
            if received >= notified.load(std::sync::atomic::Ordering::Relaxed) + 32 * 1024 * 1024 {
                notified.store(received, std::sync::atomic::Ordering::Relaxed);
                notifier.emit("vision:changed", Value::Null);
            }
        });
        let result = models.fetch(&level.spec, &state, level.bytes, &failed, progress).await;
        {
            let mut current = lock();
            current.downloading = None;
            current.error = result.as_ref().err().map(|error| (level.id, error.message.clone()));
            if result.is_ok() {
                if current.damaged.as_ref().is_some_and(|(id, _)| *id == level.id) {
                    current.damaged = None;
                }
                // La révision téléchargée sert au prochain usage.
                if current.loaded.as_ref().is_some_and(|(_, id, _)| *id == level.id) {
                    current.loaded = None;
                }
            }
        }
        if result.is_ok() && current(&state).is_none_or(|(chosen, _)| chosen.id == level.id) {
            let _ = set_choice(&state, json!(level.id));
        }
        state.emit("vision:changed", Value::Null);
    });
    Ok(())
}

/// Efface un modèle du cache. Le choix passe à un autre modèle installé, s’il y en a un.
fn remove(state: &AppState, level: &'static Level) -> AppResult<()> {
    if lock().downloading.is_some_and(|(id, _, _)| id == level.id) {
        return Err(AppError::new("Ce modèle est en cours de téléchargement."));
    }
    {
        let mut current = lock();
        if current.loaded.as_ref().is_some_and(|(_, id, _)| *id == level.id) {
            current.loaded = None;
        }
        if current.damaged.as_ref().is_some_and(|(id, _)| *id == level.id) {
            current.damaged = None;
        }
    }
    level.spec.remove_from_cache(&crate::ai::api::hub_cache()).map_err(model_error)?;
    let next = LEVELS.iter().find(|other| installed_level(other, &state.data_dir, None).is_some());
    set_choice(state, next.map_or(Value::Null, |other| json!(other.id)))?;
    state.emit("vision:changed", Value::Null);
    Ok(())
}

/// Les octets d’une image : `data` (base64) ou `path` (fichier de l’ordinateur).
fn image_bytes(args: &Value) -> AppResult<Vec<u8>> {
    if let Some(data) = opt_arg::<String>(args, "data")? {
        return base64::engine::general_purpose::STANDARD.decode(data.trim()).map_err(|_| AppError::new("`data` n’est pas du base64."));
    }
    let path: String = arg(args, "path").map_err(|_| AppError::new("Fournir l’image : `path` ou `data` (base64)."))?;
    std::fs::read(&path).map_err(|error| AppError::new(format!("Image introuvable ({path}) : {error}")))
}

/// Pour un module : un fichier du module, par son identifiant.
fn module_image(state: &AppState, args: &Value) -> AppResult<(String, crate::module_files::FileInfo, Vec<u8>)> {
    let subject: crate::accounts::api::Subject = arg(args, "subject")?;
    let space = state.space()?;
    let (info, bytes) = crate::module_files::read(&space, &subject.module, &arg::<String>(args, "id")?)?;
    if !info.mime.starts_with("image/") {
        return Err(AppError::new(format!("La compréhension des images lit une image, pas un fichier « {} ».", info.mime)));
    }
    Ok((subject.module, info, bytes))
}

/// Travail sur l’image, fait hors du fil asynchrone.
type Work = Box<dyn FnOnce(&AppState) -> AppResult<Value> + Send>;

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    let blocking = |work: Work| {
        let state = state.clone();
        async move {
            tokio::task::spawn_blocking(move || work(&state))
                .await
                .unwrap_or_else(|_| Err(AppError::new("L’image n’a pas pu être traitée.")))
        }
    };
    Some(match command {
        "vision.model" => blocking(Box::new(|state| Ok(model_status(state)))).await,
        "vision.download" => {
            let id: String = match arg(args, "level") {
                Ok(id) => id,
                Err(error) => return Some(Err(error)),
            };
            let shared = state.clone();
            blocking(Box::new(move |state| {
                download(shared, level(&id)?)?;
                Ok(model_status(state))
            }))
            .await
        }
        "vision.use" => {
            let id: String = match arg(args, "level") {
                Ok(id) => id,
                Err(error) => return Some(Err(error)),
            };
            blocking(Box::new(move |state| {
                let level = level(&id)?;
                if installed_level(level, &state.data_dir, None).is_none() {
                    return Err(AppError::new(format!("{} n’est pas téléchargé.", level.label)));
                }
                set_choice(state, json!(level.id))?;
                state.emit("vision:changed", Value::Null);
                Ok(model_status(state))
            }))
            .await
        }
        "vision.remove" => {
            let id: String = match arg(args, "level") {
                Ok(id) => id,
                Err(error) => return Some(Err(error)),
            };
            blocking(Box::new(move |state| remove(state, level(&id)?).map(|()| model_status(state)))).await
        }
        // Le cœur et l’agent : une image par son chemin ou ses octets.
        "vision.describe" => {
            let args = args.clone();
            blocking(Box::new(move |state| {
                let (reply, cached) = describe_blocking(state, None, &image_bytes(&args)?, None)?;
                Ok(reply_json(&reply, Some(cached)))
            }))
            .await
        }
        "vision.ask" => {
            let args = args.clone();
            blocking(Box::new(move |state| {
                let reply = ask_blocking(state, None, &image_bytes(&args)?, &arg::<String>(&args, "question")?)?;
                Ok(reply_json(&reply, None))
            }))
            .await
        }
        // Un module : un de ses fichiers.
        "frame.vision.describe" => {
            let args = args.clone();
            blocking(Box::new(move |state| {
                let (module, info, bytes) = module_image(state, &args)?;
                let (reply, cached) = describe_blocking(state, Some(&module), &bytes, Some(&info.sha256))?;
                Ok(reply_json(&reply, Some(cached)))
            }))
            .await
        }
        "frame.vision.ask" => {
            let args = args.clone();
            blocking(Box::new(move |state| {
                let (module, _, bytes) = module_image(state, &args)?;
                Ok(reply_json(&ask_blocking(state, Some(&module), &bytes, &arg::<String>(&args, "question")?)?, None))
            }))
            .await
        }
        "frame.vision.status" => {
            let subject: crate::accounts::api::Subject = match arg(args, "subject") {
                Ok(subject) => subject,
                Err(error) => return Some(Err(error)),
            };
            blocking(Box::new(move |state| {
                Ok(match backend_blocking(state, Some(&subject.module)) {
                    Ok(Some(backend)) => json!({
                        "ready": true,
                        "where": if matches!(backend, VisionBackend::Local(_)) { "local" } else { "remote" },
                        "model": backend.label(),
                    }),
                    Ok(None) => json!({ "ready": false, "where": null, "model": null }),
                    Err(error) if is_setup_needed(&error) => json!({ "ready": false, "where": null, "model": null }),
                    Err(error) => return Err(error),
                })
            }))
            .await
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_providers;

    fn place(cache: &Path, level: &Level, revision: &str) {
        let dir = level.spec.snapshot_dir(cache, revision);
        std::fs::create_dir_all(&dir).unwrap();
        for file in level.spec.files {
            std::fs::write(dir.join(file), b"x").unwrap();
        }
        let refs = dir.parent().unwrap().parent().unwrap().join("refs");
        std::fs::create_dir_all(&refs).unwrap();
        std::fs::write(refs.join("main"), revision).unwrap();
    }

    #[test]
    fn the_default_model_is_listed_first_and_free_for_commercial_use() {
        assert_eq!(LEVELS[0].id, DEFAULT_LEVEL);
        assert!(!LEVELS[0].non_commercial);
        for level in &LEVELS {
            assert!(level.spec.files.contains(&level.model_file) && level.spec.files.contains(&level.mmproj_file), "{}", level.id);
        }
        assert!(level("qwen2.5-vl-3b").unwrap().non_commercial);
        assert!(level("inconnu").is_err());
    }

    #[test]
    fn the_chosen_model_serves_only_when_it_is_installed() {
        let data = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let (data, cache) = (data.path(), Some(cache.path()));
        assert!(current_in(None, data, cache).is_none());
        place(cache.unwrap(), level("qwen2.5-vl-3b").unwrap(), "aaaa");
        // Aucun choix : le premier installé.
        assert_eq!(current_in(None, data, cache).unwrap().0.id, "qwen2.5-vl-3b");
        // Un choix absent du disque : rien, pas un autre modèle.
        assert!(current_in(Some("qwen3-vl-4b"), data, cache).is_none());
        place(cache.unwrap(), level("qwen3-vl-4b").unwrap(), "bbbb");
        assert_eq!(current_in(Some("qwen3-vl-4b"), data, cache).unwrap().1.revision, "bbbb");
        assert_eq!(current_in(None, data, cache).unwrap().0.id, "qwen3-vl-4b");
    }

    #[test]
    fn the_remote_messages_carry_the_image() {
        let png = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        let messages = remote_messages(&png, SYSTEM, "Que montre ce schéma ?").unwrap();
        assert_eq!(messages[0].role, "system");
        assert!(matches!(&messages[1].parts[1], ai_providers::Part::Image { mime, .. } if mime == "image/png"));
        assert!(remote_messages(b"%PDF-1.7", SYSTEM, "?").is_err());
    }

    #[test]
    fn a_description_is_kept_per_image_and_per_model() {
        let data = tempfile::tempdir().unwrap();
        let sha = "a".repeat(64);
        let local = cache_file(data.path(), &sha, &VisionBackend::Local("qwen3-vl-4b")).unwrap();
        let other = cache_file(data.path(), &sha, &VisionBackend::Local("qwen2.5-vl-7b")).unwrap();
        assert_ne!(local, other);
        assert!(local.starts_with(data.path().join("cache/vision")));
        assert!(cache_file(data.path(), "../../etc", &VisionBackend::Local("qwen3-vl-4b")).is_none());
    }

    /// Essai à la main contre un vrai service compatible OpenAI :
    /// `VISION_REMOTE_URL=http://127.0.0.1:18080 VISION_REMOTE_MODEL=qwen VISION_IMAGE=photo.jpg cargo test -- --ignored vision_par_un_vrai_service`.
    #[test]
    #[ignore]
    fn vision_par_un_vrai_service() {
        let base = std::env::var("VISION_REMOTE_URL").unwrap();
        let remote = RemoteProvider {
            base_url: ai_providers::normalize_base_url(&base).unwrap(),
            model: std::env::var("VISION_REMOTE_MODEL").unwrap_or_else(|_| "qwen".into()),
            api_key: std::env::var("VISION_REMOTE_KEY").ok(),
            voice: String::new(),
        };
        let image = std::fs::read(std::env::var("VISION_IMAGE").unwrap()).unwrap();
        let data = tempfile::tempdir().unwrap();
        let state = AppState::new(data.path()).unwrap();
        let backend = VisionBackend::Remote(remote);
        let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let _guard = runtime.enter();
        let (reply, cached) = describe_with(&state, &backend, &image, None).unwrap();
        println!("{:.2} s, {} : {}", reply.seconds, reply.model, reply.text);
        assert!(!cached && reply.text.len() > 40);
        // La même image, le même modèle : la description gardée revient tout de suite.
        let (again, cached) = describe_with(&state, &backend, &image, None).unwrap();
        assert!(cached && again.text == reply.text);
        let answer = ask_with(&state, &backend, &image, SYSTEM, "Quelle est la date du journal ?").unwrap();
        println!("{:.2} s : {}", answer.seconds, answer.text);
    }
}
