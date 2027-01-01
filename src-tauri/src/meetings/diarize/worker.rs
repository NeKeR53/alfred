//! Le processus de séparation : il charge les modèles et répond aux demandes.

use std::path::Path;

use super::listen;
use super::models::{model_error, Engine};
use crate::kernel::error::AppResult;
use crate::meetings::adapters::voice_models::{self, Models, Voiced};

pub(super) fn load(segmentation: &Path, embedding: &Path) -> AppResult<Models> {
    voice_models::load(segmentation, embedding).map_err(model_error)
}

pub(super) fn load_voices(voices: &Path, embedding: &Path) -> AppResult<Voiced> {
    let print = voice_models::load_print(embedding).map_err(model_error)?;
    Ok(Voiced { listeners: listen::Listeners::load(voices)?, print })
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
