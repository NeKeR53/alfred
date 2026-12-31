//! Le lecteur d’un modèle de langue par llama.cpp (`llamavl_sys::Reader`).

use std::path::Path;

pub(in crate::ai) struct Reader(llamavl_sys::Reader);

/// llama.cpp est-il dans cette construction ?
pub(in crate::ai) fn available() -> bool {
    llamavl_sys::available()
}

impl Reader {
    pub(in crate::ai) fn load(gguf: &Path, cpu_only: bool, threads: i32, context: i32) -> Result<Self, String> {
        llamavl_sys::Reader::load(gguf, llamavl_sys::ReaderOptions { cpu_only, threads, context }).map(Self)
    }

    /// Où se fait le calcul : « Metal », « Vulkan0 », « CPU ».
    pub(in crate::ai) fn device(&self) -> String {
        self.0.device()
    }

    pub(in crate::ai) fn width(&self) -> usize {
        self.0.width()
    }

    pub(in crate::ai) fn tokenize(&self, text: &str) -> Result<Vec<i32>, String> {
        self.0.tokenize(text)
    }

    pub(in crate::ai) fn read(&mut self, tokens: &[i32], layers: &[i32]) -> Result<Vec<f32>, String> {
        self.0.read(tokens, layers)
    }
}
