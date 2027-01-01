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

mod agenda_event;
mod agent_turn;
pub use self::agent_turn::reviewed;
mod calendar;
/// Le rattrapage d’un planning au réveil (A-40).
mod catch_up;
mod check;
mod clock;
pub use self::clock::{shutdown, start, state_changed, state_watchers};
#[cfg(test)]
pub use self::clock::{testing_reap, testing_tick};
mod commands;
pub use self::commands::{agent_list, agent_list_of, agent_remove, handle, save_from};
#[cfg(test)]
pub use self::commands::agent_save;
mod context;
mod correction;
pub use self::correction::apply_correction;
mod cron;
mod definition;
mod execution;
pub mod handover;
mod incoming;
mod instant;
mod journal;
mod launch;
mod limits;
mod listening;
/// Le filet des passages qui n’avancent plus (AP-185).
mod net;
mod origin;
mod owners;
mod reports;
pub use self::reports::reports_for_agent;
mod slot;
pub use self::slot::{name_of, running_ids};
mod stuck;
mod supervision;
mod timed;
mod trace;
mod unseen;
pub use self::unseen::unseen_failures_of;

pub use self::adapters::http::routes;
pub use self::adapters::store::agent_automations;
#[cfg(test)]
pub(crate) use self::adapters::store::slug;

#[cfg(all(test, unix))]
mod launch_tests;

#[cfg(test)]
mod tests;
