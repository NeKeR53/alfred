//! Le moteur de compréhension des images (llama.cpp) et le processus d’Alfred qui le garde chargé.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde_json::{json, Value};

use crate::documents::vision::{decode_image, CONTEXT, IMAGE_MAX_TOKENS, MAX_ANSWER_TOKENS};
use crate::kernel::error::{AppError, AppResult};
use crate::platform::compute_worker::Worker;

pub(in crate::documents) use crate::platform::compute_worker::Failure;

/// Le moteur local existe sur ce système (Mac, Windows x64).
pub(in crate::documents) fn available() -> bool {
    llamavl_sys::available()
}

/// Le processus de compréhension, vu d’Alfred. Le lâcher l’arrête.
pub(in crate::documents) struct Process(Worker);

impl Process {
    pub fn start(program: &Path, args: &[&str], dir: &Path) -> Result<Self, Failure> {
        Worker::start(program, args, dir).map(Self)
    }

    pub fn call_for(&self, args: &Value, timeout: Duration) -> Result<Value, Failure> {
        self.0.call_for(args, timeout)
    }
}

/// L’exécutable d’Alfred.
pub(in crate::documents) fn own_program() -> std::io::Result<PathBuf> {
    std::env::current_exe()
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
pub(in crate::documents) fn worker_main(args: Vec<std::ffi::OsString>) -> i32 {
    let [mode, model, mmproj, dir] = &args[..] else { return 2 };
    let cpu_only = mode == "cpu";
    let dir = Path::new(dir);
    let (model, mmproj) = (dir.join(model), dir.join(mmproj));
    crate::platform::compute_worker::serve(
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
