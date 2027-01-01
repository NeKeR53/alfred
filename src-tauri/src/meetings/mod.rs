//! Réunions : enregistrer (micro et son du système) ou importer un fichier audio ou vidéo, transcrire au fil de
//! l’eau, séparer et nommer les voix, garder le compte rendu, exporter et chercher.
//!
//! **Chemin de chargement** : la liste et une réunion se lisent dans la base d’Alfred (rapide, sur un fil bloquant).
//! L’enregistrement part dès que le micro répond ; le son du système, la transcription et la séparation des voix se
//! préparent puis tournent en tâches de fond ; la page suit leurs
//! événements : `meetings:changed` (une réunion change d’état), `meetings:segment` (un passage transcrit),
//! `meetings:level` (niveaux du micro et du système, 10 fois par seconde). Une panne du transcripteur ou de la
//! séparation des voix n’arrête pas l’enregistrement : la réunion garde son son et dit ce qui a manqué.
//!
//! **Mémoire bornée** : le son va dans un WAV écrit au fil de l’eau ; le découpeur ne garde que des niveaux ; la
//! transcription relit chaque morceau (25 s au plus) dans le fichier.

mod adapters;
pub mod api;
pub mod provide;
mod activity;
mod clips;
mod cuts;
mod folder;
mod items;
mod kept_followup;
mod recognize;
mod startup;
mod status;
mod stored;
mod suite;

pub mod alfred;
pub mod asking;
pub mod capture;
pub mod chunker;
pub mod cutter;
pub mod diarize;
pub mod echo;
pub mod followup;
pub mod identity;
pub mod live;
pub mod naming;
mod people;
pub mod replay;
pub mod providers;
pub mod scrub;
pub mod words;
mod preferences;
mod listening;
mod recording;
mod transcribing;
mod separating;
mod speakers;
mod known_voices;
mod importing;
mod library;
mod minutes;
mod commands;

pub(crate) use activity::{freeze, taken};
pub use adapters::audio_file;
pub(crate) use adapters::store::migrate;
#[cfg(test)]
pub(crate) use adapters::store::voices as saved_voices;
pub use commands::handle;
pub use startup::start;
#[cfg(test)]
pub(crate) use listening::{start_recording, stop_recording_from_pill, ONE_RECORDING};

#[cfg(test)]
pub(crate) mod tests;

// En fin de fichier : `rust-messages.mjs` arrête de lire au premier module de test.
#[cfg(test)]
#[path = "banc_tests.rs"]
mod banc;
