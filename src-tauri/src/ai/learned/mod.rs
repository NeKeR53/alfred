//! Décisions apprises (AP-91, `docs/agents-et-pastille.md`) : un mécanisme commun pour les choix qu’Alfred apprend
//! des mots de l’utilisateur. Laya 0.5, porté en Rust : le lecteur Qwen3.5-0.8B (figé, par llama.cpp) et le moteur
//! vega-U sont partagés et chargés une seule fois ; chaque décision a sa tête, sa calibration et ses exemples.
//!
//! - **Une décision** a un identifiant (`pastille/agent` ; plus tard `messagerie/tri`…), une question et des choix
//!   fermés. Ses exemples, sa tête et sa calibration sont rangés à part, par espace, jamais versionnés
//!   (`store.rs`). En apprendre une ne touche jamais les autres.
//! - **Décider** (`decide`) : n’importe qui (la pastille, un agent, une page, une fonction, une automatisation) passe
//!   par ce seul service, avec l’identifiant et un texte. Il rend le choix, les probabilités, l’abstention et la route
//!   (`auto` ou `review`). Décider n’apprend jamais rien.
//! - **Apprendre** (`learn`) : seulement les mots de l’utilisateur, par construction : sa demande, rangée par le choix final
//!   d’Alfred, ou sa correction (poids triple). Jamais un compte rendu, un message d’agent ni un contenu lu.
//!   L’apprentissage tourne en arrière-plan, une décision à la fois, jamais sur le fil de la pastille.
//! - **Mode ombre** : sous le minimum d’exemples (54 pour 8 choix), la tête prédit sans router ; l’accord avec Alfred
//!   est mesuré (`mesures.json`, journal, outil `learned_decisions`).
//! - **Choix changés** (agent ajouté, retiré, renommé) : seule la tête de cette décision réapprend. Les exemples d’un
//!   choix retiré restent dans le fichier, écartés ; ils reviennent si le choix revient. Tant que la tête n’a pas
//!   réappris, elle décide avec la question exacte sur laquelle elle a appris si les choix sont les mêmes, sinon la
//!   décision s’abstient (`review`).
//! - **Plus tard** : une décision déclarée par un module ou créée par un agent (`Owner`), structure seulement.

pub mod actions;
mod actions_choix;
pub mod adresse;
mod adresse_choix;
pub mod calibrate;
mod decide;
mod decided;
mod definition;
pub mod depart;
mod describe;
pub mod download;
mod fit;
pub mod gestes;
mod gestes_choix;
pub mod journal;
mod learn;
mod measures;
mod memory;
pub mod model;
pub mod pastille;
mod pastille_choix;
mod registry;
pub mod store;
mod teach;
mod tete;
mod tools;
pub mod vega;
#[cfg(test)]
use tete::head;

pub use download::ready;
pub use learn::{learn, routed};
pub use tools::{call, decide_command, handle, tools};

#[cfg(test)]
use decided::Weighable;
#[cfg(test)]
use memory::keep_read;
#[cfg(test)]
pub(crate) use memory::store;
#[cfg(test)]
use registry::start_key;

#[cfg(test)]
mod tests_head;
#[cfg(test)]
mod tests_pastille;
#[cfg(test)]
mod tests_golden;
