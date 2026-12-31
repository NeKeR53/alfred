//! Ce que tout le monde peut citer : erreurs, textes, base du poste, état, événements, ports.

pub(crate) mod adapters;
pub(crate) mod app_db;
pub(crate) mod awake;
pub(crate) mod blocking;
pub(crate) mod busy;
pub(crate) mod clock;
pub(crate) mod contracts;
pub(crate) mod conversation_scope;
pub(crate) mod document_blocks;
pub(crate) mod edit_distance;
pub(crate) mod error;
pub(crate) mod events;
pub(crate) mod held;
pub(crate) mod hex;
pub(crate) mod i18n;
pub(crate) mod inline_text;
pub(crate) mod layout;
pub(crate) mod listening_pass;
pub(crate) mod liveness;
pub(crate) mod parts;
pub(crate) mod ports;
pub(crate) mod quiet;
pub(crate) mod reach;
pub(crate) mod script_stop;
pub(crate) mod sql;
pub(crate) mod state;
pub(crate) mod text;
pub(crate) mod space;

pub(crate) use adapters::base::Base;
