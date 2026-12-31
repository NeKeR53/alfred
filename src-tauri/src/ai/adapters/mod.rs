//! La technique du domaine `ai` : base, disque, réseau, programmes. Aucune décision (`docs/domaines.md`).

pub(in crate::ai) mod compute_process;
pub(in crate::ai) mod decision_files;
pub(in crate::ai) mod decision_store;
pub(in crate::ai) mod deployment;
pub(in crate::ai) mod hf_cache;
pub(in crate::ai) mod hub;
pub(in crate::ai) mod laya_candle;
#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
pub(in crate::ai) mod laya_ggml;
pub(in crate::ai) mod laya_tokenizer;
pub(in crate::ai) mod model_store;
pub(in crate::ai) mod module_manifests;
pub(in crate::ai) mod reader;
pub(in crate::ai) mod service_http;
pub(in crate::ai) mod vega_weights;
