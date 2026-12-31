//! La technique du domaine `meetings` : base, disque, réseau, programmes. Aucune décision (`docs/domaines.md`).

pub mod audio_file;
pub(in crate::meetings) mod disk;
pub(in crate::meetings) mod files;
pub(in crate::meetings) mod identity_store;
pub(in crate::meetings) mod microphone;
pub(in crate::meetings) mod scrub_store;
pub(in crate::meetings) mod store;
pub(in crate::meetings) mod system_user;
pub(in crate::meetings) mod voice_listener;
pub(in crate::meetings) mod voice_models;
