//! Qwen3-TTS (qwentts.cpp) : charge un modèle, clone une voix, dit une phrase morceau par morceau.

/// Le moteur est compilé pour cet ordinateur.
pub fn available() -> bool {
    cfg!(qwentts)
}

/// Taux des échantillons, en entrée comme en sortie (mono).
pub const RATE: u32 = 24_000;

#[cfg(qwentts)]
mod e5;
#[cfg(qwentts)]
mod engine;
#[cfg(qwentts)]
mod laya;
#[cfg(qwentts)]
pub use e5::{E5Shape, E5};
#[cfg(qwentts)]
pub use engine::{Engine, Voice};
#[cfg(qwentts)]
pub use laya::{Laya, LayaShape};
