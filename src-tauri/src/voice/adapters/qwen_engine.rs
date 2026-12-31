//! Le moteur de la voix d’Alfred : Qwen3-TTS en C++ (crate `qwentts-sys`).

/// Taux des échantillons, en entrée comme en sortie (mono).
#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
pub const RATE: u32 = qwentts_sys::RATE;

/// Le moteur est compilé pour cet ordinateur.
pub fn available() -> bool {
    qwentts_sys::available()
}

#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
pub use loaded::{Engine, Voice};

#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
mod loaded {
    use std::path::Path;

    /// Une voix clonée, gardée en mémoire.
    pub struct Voice(qwentts_sys::Voice);

    /// Le modèle chargé.
    pub struct Engine(qwentts_sys::Engine);

    impl Engine {
        pub fn load(talker: &Path, codec: &Path, cpu_only: bool) -> Result<Self, String> {
            qwentts_sys::Engine::load(talker, codec, cpu_only).map(Self)
        }

        pub fn clone_voice(&self, samples: &[f32], text: &str) -> Result<Voice, String> {
            self.0.clone_voice(samples, text).map(Voice)
        }

        /// Dit `text` : chaque morceau part à `each`, qui rend `false` pour arrêter.
        pub fn speak(
            &self,
            voice: &Voice,
            text: &str,
            language: &str,
            each: impl FnMut(&[f32]) -> bool,
            cancelled: impl Fn() -> bool,
        ) -> Result<(), String> {
            self.0.speak(&voice.0, text, language, each, cancelled).map(|_| ())
        }
    }
}
