//! Ce qui appelle les domaines : fenêtre, serveur local, outils et ligne de commande des agents, démarrage, assemblage.

pub(crate) mod agent_app;
pub(crate) mod agent_cli;
pub(crate) mod agent_tools;
pub(crate) mod app_update;
pub(crate) mod assembly;
pub(crate) mod background;
pub(crate) mod dispatch;
pub(crate) mod modules_overview;
pub(crate) mod notify_command;
pub(crate) mod page_windows;
pub(crate) mod server;
pub(crate) mod startup;
#[cfg(feature = "verify")]
pub(crate) mod verify;
pub(crate) mod watchman;
pub(crate) mod watchman_desktop;

pub mod api;
pub mod provide;
