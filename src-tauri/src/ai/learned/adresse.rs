//! À qui parle-t-on (AP-146) : la décision apprise `conversation/adresse`. Pendant la conversation continue, elle lit
//! chaque phrase finie et dit ce qu’Alfred doit en faire.
//!
//! - **Choix** : `demande` (la phrase demande quelque chose à Alfred), `aide` (elle ne lui parle pas, mais il aiderait
//!   tout de suite), `rien` (les gens se parlent, parlent d’Alfred, pensent à voix haute, ou bruit).
//! - **Texte lu** : la phrase, les deux précédentes avant elle, avec « Vous : », « Autre : » ou « Alfred : »
//!   ([`read_text`]).
//! - **Pré-entraînée** : exemples de départ en cinq langues (`adresse_depart.json`), jamais ceux du jeu d’essai
//!   (`essai_adresse.json`).
//! - **Appel par le nom** ([`calls_alfred`]) et **suite** ([`act`]) : des règles pures, testées sans modèle. Quand
//!   l’utilisateur l’appelle en tête, ou lui pose une question en le tutoyant, la demande part même si le modèle
//!   doute (AP-173). Nommé ailleurs sans modèle sûr, elle se propose (Oui / Non).

use std::sync::Arc;

pub use super::adresse_choix::{act, read_text, Choice};
#[cfg(test)]
pub use super::adresse_choix::*;
pub use super::adresse_choix::{sure, ID};
use super::decide::decide_soon;
use super::decided::{Outcome, Waited, WAIT};
use super::measures::count;
use crate::kernel::error::AppError;
use crate::kernel::state::AppState;

/// Ce que dit le modèle de ce texte : le choix, sûr ou non. N’attend jamais plus de [`WAIT`]. Modèle absent, froid,
/// lent ou en panne : `None`, et la règle du nom décide.
pub async fn read(state: &Arc<AppState>, text: &str) -> Option<Choice> {
    let count = |outcome: Outcome| crate::kernel::blocking::run(|| count(state, ID, outcome));
    let decided = match decide_soon(state, ID, text).await {
        Waited::Decided(decided) => decided,
        Waited::Missing => return None,
        Waited::Failed(error) => {
            failed(&error);
            count(Outcome::Failed);
            return None;
        }
        Waited::Cold(_) => {
            count(Outcome::Cold);
            return None;
        }
        Waited::Slow(_) => {
            log::info!("Conversation : Laya au-delà de {} ms, la phrase ne part que si elle appelle Alfred", WAIT.as_millis());
            count(Outcome::Slow);
            return None;
        }
    };
    let choice = sure(&decided);
    count(if choice.is_some() { Outcome::Sure } else { Outcome::Unsure });
    log::info!("Conversation : « {} » à {:.0} % en {} ms", decided.choice, decided.confidence * 100.0, decided.ms);
    choice
}

/// Une panne se dit une fois dans le journal.
fn failed(error: &AppError) {
    static TOLD: std::sync::Once = std::sync::Once::new();
    TOLD.call_once(|| log::warn!("Conversation : Laya indisponible ({})", error.message));
}

#[cfg(test)]
mod tests;
