//! Outils du système sans métier : git, processus, exécution bloquante isolée, adresses, éditeur.

pub(crate) mod app_backups;
pub(crate) mod compute_worker;
pub(crate) mod editor_command;
pub(crate) mod files;
pub(crate) mod git;
pub(crate) mod git_network;
pub(crate) mod host_open;
pub(crate) mod isolated;
pub(crate) mod journal_local;
pub(crate) mod links;
pub(crate) mod onnx_runtime;
pub(crate) mod panics;
pub(crate) mod process_tree;
pub(crate) mod programs;
pub(crate) mod section_icons;
pub(crate) mod socle_ui;
pub(crate) mod system_notifications;
pub(crate) mod system_roots;
pub(crate) mod wav;
pub(crate) mod webview;
#[cfg(windows)]
pub(crate) mod windows_env;
