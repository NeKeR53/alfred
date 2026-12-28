//! La couche de décision entre sa voix et les agents (AP-174) : la décision apprise `pastille/action`.
//!
//! Dans l’ordre : les règles écrites (`pill/orders.rs`), puis Laya, puis l’agent. Laya lit la phrase et la situation de
//! l’écran, et dit une action de [`ACTIONS`], ou `agent`. Le numéro et le nom de voix se lisent dans les mots, par le
//! code. Une action impossible sur cet écran ne compte jamais. Devant une question qui attend, seule `pastille/geste`
//! lit (accords).
//!
//! **Livrée apprise** (`actions_tete.json`) : apprendre ses phrases de départ prend des minutes. La tête est faite des
//! seules phrases de `actions_depart.json` (`tests_actions.rs`). Des exemples de l’utilisateur la font réapprendre.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use super::store::{self, Example, Source, Trained};
use super::{Definition, Owner, Waited};
use crate::state::AppState;

pub const ID: &str = "pastille/action";
/// Au-delà, une demande : elle va à l’agent sans lecture.
const MAX_WORDS: usize = 12;
const INSTRUCTIONS: &str = "Alfred doit-il faire lui-même une action à l’écran, et laquelle ?";
/// Le choix qui n’agit pas.
pub const AGENT: &str = "agent";

/// Les situations d’une phrase de départ (voir [`situation`]).
const NOTHING: &str = "[présentation : aucune ; écran : rien ; écoute : non ; discussion : non]";
const WAITING: &str = "[présentation : prête ; écran : rien ; écoute : non ; discussion : non]";
const TELLING: &str = "[présentation : en cours ; écran : contenu ; écoute : non ; discussion : non]";
const PAUSED: &str = "[présentation : en pause ; écran : contenu ; écoute : non ; discussion : non]";
const DONE: &str = "[présentation : finie ; écran : contenu ; écoute : non ; discussion : non]";
const VIEW: &str = "[présentation : aucune ; écran : contenu ; écoute : non ; discussion : non]";
const LISTENING: &str = "[présentation : aucune ; écran : rien ; écoute : oui ; discussion : non]";
const LIVE: &str = "[présentation : aucune ; écran : rien ; écoute : oui ; discussion : oui]";

const ANY: &[&str] = &[NOTHING, WAITING, VIEW, TELLING];
const TOLD: &[&str] = &[TELLING, PAUSED, DONE];
const SHOWN: &[&str] = &[VIEW, TELLING, PAUSED, DONE];

/// Une action : identifiant, nom montré, texte lu par le modèle, seuil, situations de ses phrases de départ. En ajouter
/// une : une ligne ici, son ordre dans [`order`], ses phrases, ses cas au corpus.
pub const ACTIONS: &[(&str, &str, &str, f64, &[&str])] = &[
    ("open", "Ouvrir", "ouvrir ce qui est annoncé", 0.6, &[WAITING, NOTHING]),
    ("start", "Lancer", "lancer la présentation", 0.6, &[WAITING, PAUSED]),
    ("pause", "Pause", "mettre la présentation en pause", 0.6, &[TELLING]),
    ("resume", "Continuer", "continuer la présentation", 0.6, &[PAUSED]),
    ("replay", "Rejouer", "redire la diapositive devant lui", 0.6, TOLD),
    ("restart", "Recommencer", "recommencer la présentation depuis le début", 0.6, TOLD),
    ("play", "Diapo", "aller à la diapositive dont il dit le numéro", 0.6, SHOWN),
    ("next", "Suivante", "passer à la suivante", 0.6, SHOWN),
    ("previous", "Précédente", "revenir à la précédente", 0.6, SHOWN),
    ("close", "Fermer", "arrêter et fermer ce qui est montré", 0.6, SHOWN),
    ("reopen", "Rouvrir", "rouvrir ce qui vient d’être fermé", 0.6, &[NOTHING]),
    ("voice", "Voix", "changer la voix du récit", 0.6, TOLD),
    ("live_start", "Discussion", "commencer la conversation en continu", 0.8, &[NOTHING, VIEW]),
    ("live_stop", "Fin de discussion", "couper la conversation en continu", 0.8, &[LIVE]),
    ("listen_start", "Écouter", "commencer à écouter et enregistrer la réunion", 0.8, &[NOTHING, VIEW]),
    ("listen_stop", "Fin d’écoute", "arrêter l’écoute de la réunion", 0.8, &[LISTENING]),
    ("stack", "Notifications", "montrer la pile des notifications", 0.6, ANY),
    ("close_all", "Tout fermer", "fermer tout ce qui est à l’écran", 0.6, &[VIEW, NOTHING]),
    ("hush", "Se taire", "couper la voix d’Alfred", 0.6, ANY),
    ("meeting_show", "Réunion en grand", "montrer en grand la réunion en cours", 0.7, &[LISTENING]),
    ("open_app", "Application", "ouvrir l’application Alfred", 0.7, ANY),
    (AGENT, "Agent", "une demande, une question ou autre chose pour un agent", 1.0, &[NOTHING, WAITING, VIEW, TELLING, PAUSED, DONE, LISTENING, LIVE]),
];

pub fn definition() -> Definition {
    Definition {
        id: ID.to_string(),
        owner: Owner::Alfred,
        title: crate::i18n::fr("Quelle action de la pastille l’utilisateur demande-t-il ?").to_string(),
        instructions: INSTRUCTIONS.to_string(),
        choices: ACTIONS.iter().map(|(id, name, text, ..)| (id.to_string(), name.to_string(), text.to_string())).collect(),
        rest: AGENT,
    }
}

/// La phrase et la situation, telles que le modèle les lit.
pub fn read_text(said: &str, situation: &str) -> String {
    format!("{said}\n{situation}")
}

/// La situation, toujours dans la même forme. `tale` : `None` (aucune), ou « prête », « en cours », « en pause », « finie ».
pub fn situation(tale: Option<&str>, shown: bool, listening: bool, live: bool) -> String {
    let yes = |on: bool| if on { "oui" } else { "non" };
    format!("[présentation : {} ; écran : {} ; écoute : {} ; discussion : {}]", tale.unwrap_or("aucune"), if shown { "contenu" } else { "rien" }, yes(listening), yes(live))
}

fn written() -> &'static BTreeMap<String, BTreeMap<String, Vec<String>>> {
    static WRITTEN: OnceLock<BTreeMap<String, BTreeMap<String, Vec<String>>>> = OnceLock::new();
    WRITTEN.get_or_init(|| serde_json::from_str(include_str!("actions_depart.json")).unwrap_or_default())
}

/// Les phrases de départ, chacune dans une situation où elle se dit.
pub fn starts() -> Vec<Example> {
    ACTIONS
        .iter()
        .flat_map(|(id, .., situations)| {
            let phrases = written().get(*id).into_iter().flat_map(|languages| languages.values().flatten());
            phrases.enumerate().map(move |(at, said)| Example {
                text: read_text(said, situations[at % situations.len()]),
                label: id.to_string(),
                source: Source::Depart,
                weight: Source::Depart.weight(),
                at: 0,
            })
        })
        .collect()
}

/// La tête livrée avec l’application.
pub fn shipped() -> Option<Trained> {
    store::parse_trained(include_bytes!("actions_tete.json"))
}

/// L’action d’une réponse calibrée, si sa confiance suffit. `None` : l’agent.
pub fn confident(id: &str, confidence: f64) -> Option<&'static str> {
    ACTIONS.iter().find(|(known, _, _, threshold, _)| *known == id && *known != AGENT && confidence >= *threshold).map(|(known, ..)| *known)
}

/// L’action que Laya lit dans `text` (avec sa situation), si elle est sûre. N’attend jamais plus de [`super::WAIT`] :
/// modèle absent, froid, lent ou en panne, l’agent lit.
pub async fn read(state: &Arc<AppState>, text: &str) -> Option<&'static str> {
    match super::decide_soon(state, ID, text).await {
        Waited::Decided(decided) => {
            log::info!("Action à la voix : « {} » à {:.0} % en {} ms", decided.choice, decided.confidence * 100.0, decided.ms);
            confident(&decided.choice, decided.confidence).filter(|_| decided.served)
        }
        Waited::Failed(error) => {
            log::warn!("Action à la voix non lue : {}", error.message);
            None
        }
        Waited::Missing | Waited::Cold(_) | Waited::Slow(_) => None,
    }
}

/// Assez court pour une action.
pub fn is_short(text: &str) -> bool {
    !text.contains('\n') && text.split_whitespace().count() <= MAX_WORDS
}

#[cfg(test)]
#[path = "tests_actions.rs"]
mod tests;
