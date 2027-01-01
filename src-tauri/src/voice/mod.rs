//! Voix d’Alfred : dictée (modèle local, avec transcribe.cpp) et lecture à voix haute (voix du système ou
//! Kokoro). Le moteur est repris d’Argos (`argos-voice`), sans l’écoute mains libres.
//!
//! Un seul micro pour toute l’application : la page Agent ou une page de l’espace l’ouvre, et seul celui qui l’a
//! ouvert peut le fermer. Une page de l’espace doit avoir l’accord de l’utilisateur (« le micro »), demandé une fois.
//! La lecture, elle, est une file unique : une nouvelle lecture coupe la précédente.

pub(crate) mod adapters;
pub mod api;
pub mod provide;
pub(crate) mod stream_trouble;

pub(crate) use api::audio;
pub use api::missing_model_message;

pub(crate) mod capture;
mod chosen_voice;
mod commands;
mod config;
pub(crate) mod dictation;
pub(crate) mod dictation_models;
pub(crate) mod elsewhere;
mod engine;
mod error;
mod event;
mod failed_voices;
pub(crate) mod files;
mod graphics;
mod holder;
pub(crate) mod library;
mod listening;
pub(crate) mod meeting_mic;
mod messages;
mod migration;
pub(crate) mod names;
pub(crate) mod output;
mod preload;
mod resample;
pub(crate) mod reply;
mod running;
pub(crate) mod said;
mod sentences;
mod service;
mod settings;
mod shelf;
mod speaking;
pub(crate) mod speech_model;
mod speech_worker;
mod spoken_trace;
mod stored;
pub(crate) mod stt;
mod stt_worker;
pub(crate) mod tts;
mod voice_sound;
mod voicing;
mod whisper;

pub use commands::handle;
pub use config::{LibraryVoice, VoiceConfig};
pub use error::VoiceError;
pub(crate) use graphics::fits_alfred_voice;
pub use preload::preload;
#[cfg(test)]
pub(crate) use running::{drop_voice, use_mute_voice};
#[cfg(test)]
pub use settings::load_config;
pub use speech_worker::{main as speech_worker_main, WORKER_FLAG as SPEECH_WORKER_FLAG};
#[cfg(test)]
pub use stored::save_config;
pub use stt_worker::{main as stt_worker_main, WORKER_FLAG as STT_WORKER_FLAG};
