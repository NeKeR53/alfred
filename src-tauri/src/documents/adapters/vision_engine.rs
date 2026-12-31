//! Le moteur de compréhension des images (llama.cpp) et le processus d’Alfred qui le garde chargé.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use serde_json::Value;

use crate::kernel::error::AppResult;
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

/// Le moteur chargé.
pub(in crate::documents) struct Engine(Mutex<llamavl_sys::Vision>);

/// Charge le modèle ; rend aussi l’appareil qui calcule, tel que le moteur le nomme.
pub(in crate::documents) fn load(
    model: &Path,
    mmproj: &Path,
    cpu_only: bool,
    threads: i32,
    context: i32,
    image_max_tokens: i32,
) -> Result<(Engine, String), String> {
    let options = llamavl_sys::Options { cpu_only, threads, context, image_max_tokens };
    let vision = llamavl_sys::Vision::load(model, mmproj, options)?;
    let device = vision.device().to_string();
    Ok((Engine(Mutex::new(vision)), device))
}

impl Engine {
    pub fn ask(&self, image: &image::RgbImage, system: Option<&str>, question: &str, max_tokens: i32) -> Result<llamavl_sys::Answer, String> {
        let mut vision = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        vision.ask(image.as_raw(), image.width(), image.height(), system, question, max_tokens)
    }
}

/// Sert les demandes du processus de compréhension, jusqu’à la fin de son entrée.
pub(in crate::documents) fn serve(
    load: impl FnOnce() -> AppResult<(Engine, String)>,
    answer: impl Fn(&Engine, &Value) -> AppResult<Value>,
) -> i32 {
    crate::platform::compute_worker::serve(load, answer)
}
