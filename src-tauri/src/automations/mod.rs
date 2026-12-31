//! Automatisations : l’utilisateur fait exécuter une action sans la lancer lui-même. Un déclencheur (un planning
//! cron, un appel HTTP local, un script) lance une action : des fonctions dans l’ordre (étapes déterministes, avec
//! des conditions simples), un script (une fonction de module qui enchaîne les autres), ou une conversation avec
//! l’agent. L’historique de chaque passage, et de chaque étape, va au Journal. Les choix sont expliqués dans
//! `docs/automatisations.md`.
//!
//! Une automatisation appartient au poste : elle est rangée dans la base d’Alfred, jamais dans le dossier de
//! l’espace, qui est versionné et que l’agent écrit. Créée ou modifiée, par l’utilisateur ou par un agent, elle est active tout
//! de suite, dans tout mode ; un script modifié ne la met pas en attente (validation retirée le 2026-12-22,
//! `docs/garde-fous.md`). Rien ne tourne quand Alfred est fermé ; une heure passée en veille est rattrapée (A-40).

mod adapters;
pub mod api;
pub mod provide;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, RawQuery, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Json;
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, Timelike, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::accounts::api::Subject;
use crate::agents::api::Runs;
use crate::kernel::space::{valid_id, Space};
use crate::kernel::state::AppState;

mod supervision;
pub use supervision::{apply_correction, reports_for_agent, unseen_failures_of};

mod launch;

mod listening;
pub mod handover;

mod timed;

/// Le rattrapage d’un planning au réveil (A-40).
mod catch_up;

/// Le filet des passages qui n’avancent plus (AP-185).
mod net;

mod cron;
use self::cron::*;

mod definition;
use self::definition::*;

use self::adapters::files;
use self::adapters::store::*;
pub use self::adapters::store::agent_automations;
pub(crate) use self::adapters::store::slug;

mod context;
use self::context::*;

mod check;
use self::check::*;

mod execution;
use self::execution::*;
pub use self::execution::{name_of, running_ids};

mod agent_turn;
use self::agent_turn::*;
pub use self::agent_turn::reviewed;

mod clock;
use self::clock::*;
pub use self::clock::{shutdown, start, state_changed, state_watchers};
#[cfg(test)]
pub use self::clock::{testing_reap, testing_tick};

mod http;
use self::http::*;
pub use self::http::routes;

mod commands;
use self::commands::*;
pub use self::commands::{agent_list, agent_list_of, agent_remove, handle, save_from};
#[cfg(test)]
pub use self::commands::agent_save;

/// Une ligne au journal d’exécution de l’espace.
fn log_line(state: &AppState, kind: &str, subject: &str, ok: bool, duration_ms: Option<u64>, summary: &str, detail: Option<&Value>) {
    state.port::<dyn crate::functions::api::Functions>().record(state, crate::functions::api::Line { kind, subject, ok, duration_ms, summary, detail });
}

/// Réveil de la boucle du planning : un passage part au plus 15 secondes après sa minute.
const WAKE_EVERY: Duration = Duration::from_secs(15);
/// Taille maximale du corps d’un appel HTTP.
const BODY_LIMIT: usize = 2 * 1024 * 1024;
/// Au-delà, l’appelant HTTP reçoit 202 et la fonction continue (comme les webhooks des modules).
const SYNC_WAIT: Duration = if cfg!(test) { Duration::from_millis(400) } else { Duration::from_secs(25) };
/// Sortie gardée au Journal pour un passage, en caractères.
const OUTPUT_KEPT: usize = 4000;
/// Clé de l’entrée réservée à ce que le déclencheur apporte (corps d’un appel HTTP, données d’un script).
pub const EVENT_KEY: &str = "event";

#[cfg(all(test, unix))]
mod launch_tests;

#[cfg(test)]
mod tests;
