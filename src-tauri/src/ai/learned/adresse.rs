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

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use super::store::{Example, Source};
use super::{Decided, Definition, Outcome, Owner, Waited, WAIT};
use crate::kernel::error::AppError;
use crate::kernel::state::AppState;

#[cfg(test)]
pub use crate::ai::api::calls_alfred;
pub use crate::ai::api::{Action, Call, Choice, Speaker, ADDRESS_ID as ID};

/// Longueur la plus longue du texte lu, en caractères.
pub const MAX_READ: usize = 400;

const INSTRUCTIONS: &str = "La dernière phrase demande-t-elle quelque chose à Alfred, l’assistant qui écoute ?";

/// (choix, identifiant, nom montré, texte lu par le modèle).
const CHOICES: [(Choice, &str, &str, &str); 3] = [
    (Choice::Request, "demande", "Une demande", "demande quelque chose à Alfred"),
    (Choice::Help, "aide", "Une aide utile", "ne lui parle pas, mais une information ou une action d’Alfred aiderait tout de suite"),
    (Choice::Rest, "rien", "Rien", "les gens se parlent entre eux, parlent d’Alfred, pensent à voix haute, ou bruit"),
];

impl Choice {
    pub fn id(self) -> &'static str {
        CHOICES.iter().find(|(choice, ..)| *choice == self).map_or("rien", |(_, id, ..)| id)
    }

    pub fn from_id(id: &str) -> Option<Self> {
        CHOICES.iter().find(|(_, known, ..)| *known == id).map(|(choice, ..)| *choice)
    }
}

pub fn definition() -> Definition {
    Definition {
        id: ID.to_string(),
        owner: Owner::Alfred,
        title: crate::kernel::i18n::fr("Cette phrase de la conversation est-elle pour Alfred ?").to_string(),
        instructions: INSTRUCTIONS.to_string(),
        choices: CHOICES.iter().map(|(_, id, name, text)| (id.to_string(), name.to_string(), text.to_string())).collect(),
        rest: "rien",
    }
}

/// Phrases de départ, par choix puis par langue.
fn written() -> &'static BTreeMap<String, BTreeMap<String, Vec<String>>> {
    static WRITTEN: OnceLock<BTreeMap<String, BTreeMap<String, Vec<String>>>> = OnceLock::new();
    WRITTEN.get_or_init(|| serde_json::from_str(include_str!("adresse_depart.json")).unwrap_or_default())
}

/// Un choix est sûr si sa probabilité calibrée passe ce seuil (mesures : `docs/agents-et-pastille.md`, AP-146).
pub const SURE: f64 = 0.7;

/// Une phrase écrite telle que le modèle la lira : sans locuteur dit, c’est l’utilisateur.
pub fn as_read(written: &str) -> String {
    let marked = ["Vous : ", "Autre : ", "Alfred : "].iter().any(|mark| written.starts_with(mark));
    if marked { written.to_string() } else { format!("Vous : {written}") }
}

/// Phrases de départ de la décision.
pub fn starts() -> Vec<Example> {
    written()
        .iter()
        .flat_map(|(choice, languages)| languages.values().flatten().map(move |text| (choice, text)))
        .map(|(choice, text)| Example { text: as_read(text), label: choice.clone(), source: Source::Depart, weight: Source::Depart.weight(), at: 0 })
        .collect()
}

/// Le texte lu : la phrase entière d’abord, puis les précédentes (la plus récente d’abord) tant que la place reste.
/// `previous` : (marque, mots), de la plus ancienne à la plus récente.
pub fn read_text(previous: &[(&str, &str)], mark: &str, phrase: &str) -> String {
    let line = |mark: &str, text: &str| format!("{mark} : {}", text.split_whitespace().collect::<Vec<_>>().join(" "));
    let mut text: String = line(mark, phrase).chars().take(MAX_READ).collect();
    for (mark, said) in previous.iter().rev().take(2) {
        let longer = format!("{}\n{text}", line(mark, said));
        if longer.chars().count() > MAX_READ {
            break;
        }
        text = longer;
    }
    text
}

/// Le geste d’une décision, si elle est sûre.
pub fn sure(decided: &Decided) -> Option<Choice> {
    confident(&decided.choice, decided.confidence).filter(|_| decided.served)
}

pub fn confident(id: &str, confidence: f64) -> Option<Choice> {
    Choice::from_id(id).filter(|_| confidence >= SURE)
}

/// Ce que dit le modèle de ce texte : le choix, sûr ou non. N’attend jamais plus de [`WAIT`]. Modèle absent, froid,
/// lent ou en panne : `None`, et la règle du nom décide.
pub async fn read(state: &Arc<AppState>, text: &str) -> Option<Choice> {
    let count = |outcome: Outcome| crate::kernel::blocking::run(|| super::count(state, ID, outcome));
    let decided = match super::decide_soon(state, ID, text).await {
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

// ---------------------------------------------------------------------------------------------------------------
// Le nom
// ---------------------------------------------------------------------------------------------------------------

// ---------------------------------------------------------------------------------------------------------------
// Ce qui se passe ensuite
// ---------------------------------------------------------------------------------------------------------------

/// `choice` : le choix sûr de Laya, ou rien (pas sûr, absent, froid, lent, en panne). `following` : la phrase suit de
/// moins de 20 s une réponse d’Alfred à l’utilisateur.
pub fn act(choice: Option<Choice>, called: Call, speaker: Speaker, following: bool) -> Action {
    // Il l’appelle : il attend une réponse, même si le modèle doute.
    if speaker == Speaker::User && matches!(called, Call::Head | Call::Asked) {
        return Action::Direct;
    }
    match choice {
        Some(Choice::Request) if speaker == Speaker::User && (called != Call::No || following) => Action::Direct,
        Some(Choice::Help) if speaker == Speaker::User && called != Call::No => Action::Direct,
        Some(Choice::Request) => Action::Propose,
        Some(Choice::Help) => Action::Help,
        Some(Choice::Rest) => Action::Nothing,
        None if speaker == Speaker::User && called == Call::Elsewhere => Action::Propose,
        None => Action::Nothing,
    }
}

#[cfg(test)]
mod tests;
