//! La technique de la voix : micro, haut-parleur, modèles, processus, disque, base et système.

pub(crate) mod default_output;
pub(crate) mod dictation_engine;
pub(crate) mod dictation_process;
pub(crate) mod disk;
pub(crate) mod environment;
#[cfg(windows)]
pub(crate) mod graphics_cards;
pub(crate) mod kokoro;
pub(crate) mod meeting_bridge;
pub(crate) mod microphone;
#[cfg(any(target_os = "macos", windows))]
pub(crate) mod other_apps;
pub(crate) mod qwen_engine;
pub(crate) mod qwen_process;
pub(crate) mod said_store;
pub(crate) mod speaker;
pub(crate) mod system_voice;
pub(crate) mod worker_exit;
