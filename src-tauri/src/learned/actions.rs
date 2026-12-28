//! La couche de décision entre sa voix et les agents (AP-174) : la décision apprise `pastille/action`.
//!
//! Dans l’ordre : les règles écrites (`pill/orders.rs`), puis Laya, puis l’agent. Laya lit la phrase et la situation de
//! l’écran, et dit une action de [`ACTIONS`], ou `agent`. Le numéro et le nom de voix se lisent dans les mots, par le
//! code. Une action impossible sur cet écran ne compte jamais. Devant une question qui attend, seule `pastille/geste`
//! lit (accords).
//!
//! **Livrée apprise** (`actions_tete.json`) : apprendre ses phrases de départ prend des minutes. La tête est faite des
//! seules phrases de `actions_depart/` (`tests_actions.rs`). Une correction de l’utilisateur se retient pour les mêmes mots.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use super::store::{self, Example, Source, Trained};
use super::{Definition, Owner, Waited};
use crate::state::AppState;

pub const ID: &str = "pastille/action";
/// Au-delà, une demande : elle va à l’agent sans lecture.
const MAX_WORDS: usize = 18;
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
const ALL: &[&str] = &[NOTHING, WAITING, VIEW, TELLING, PAUSED, DONE, LISTENING, LIVE];

/// Une action : identifiant, nom montré, seuil, situations de ses phrases de départ. En ajouter une : une ligne ici, son
/// ordre dans `of_action`, ses phrases dans `actions_depart/`, ses cas au corpus. Le modèle lit l’identifiant seul : la
/// question reste courte avec cinquante actions.
pub const ACTIONS: &[(&str, &str, f64, &[&str])] = &[
    ("open", "Ouvrir", 0.7, &[WAITING, NOTHING]),
    ("start", "Lancer", 0.7, &[WAITING, PAUSED]),
    ("pause", "Pause", 0.7, &[TELLING]),
    ("resume", "Continuer", 0.7, &[PAUSED]),
    ("replay", "Redire", 0.7, TOLD),
    ("restart", "Recommencer", 0.7, TOLD),
    ("play", "Diapo", 0.7, SHOWN),
    ("next", "Suivante", 0.7, SHOWN),
    ("previous", "Précédente", 0.7, SHOWN),
    ("close", "Fermer", 0.7, SHOWN),
    ("reopen", "Rouvrir", 0.7, &[NOTHING]),
    ("voice", "Voix", 0.7, TOLD),
    ("live_start", "Discussion", 0.9, &[NOTHING, VIEW]),
    ("live_stop", "Fin de discussion", 0.9, &[LIVE]),
    ("listen_start", "Écouter", 0.9, &[NOTHING, VIEW]),
    ("listen_stop", "Fin d’écoute", 0.9, &[LISTENING]),
    ("stack", "Notifications", 0.7, ANY),
    ("close_all", "Tout fermer", 0.7, &[VIEW, NOTHING]),
    ("hush", "Se taire", 0.7, ANY),
    ("meeting_show", "Réunion en grand", 0.8, &[LISTENING]),
    ("open_app", "Application Alfred", 0.8, ANY),
    ("undo", "Annuler", 0.8, ANY),
    ("running", "Travaux en cours", 0.7, ALL),
    ("stop_work", "Arrêter le travail", 0.9, ALL),
    ("settings", "Réglages", 0.8, ANY),
    ("volume_up", "Plus fort", 0.7, ALL),
    ("volume_down", "Moins fort", 0.7, ALL),
    ("volume_set", "Volume", 0.7, ALL),
    ("mute", "Couper le son", 0.8, ALL),
    ("unmute", "Remettre le son", 0.7, ALL),
    ("timer", "Minuteur", 0.7, ALL),
    ("reminder", "Rappel", 0.8, ALL),
    ("alarms", "Minuteurs en cours", 0.7, ALL),
    ("cancel", "Annuler un minuteur", 0.8, ALL),
    ("music_pause", "Musique en pause", 0.7, ALL),
    ("music_resume", "Musique", 0.7, ALL),
    ("music_next", "Morceau suivant", 0.7, ALL),
    ("music_previous", "Morceau précédent", 0.7, ALL),
    ("app_open", "Ouvrir une application", 0.8, ALL),
    ("lock", "Verrouiller", 0.9, ALL),
    ("brightness_up", "Plus lumineux", 0.7, ALL),
    ("brightness_down", "Moins lumineux", 0.7, ALL),
    ("brightness_set", "Luminosité", 0.7, ALL),
    ("capture", "Capture d’écran", 0.8, ALL),
    ("time", "Heure", 0.7, ALL),
    ("date", "Date", 0.7, ALL),
    ("battery", "Batterie", 0.7, ALL),
    ("next_event", "Prochain rendez-vous", 0.7, ALL),
    ("silence", "Silence", 0.8, ALL),
    ("silence_end", "Fin du silence", 0.8, ALL),
    (AGENT, "Agent", 1.0, ALL),
];

pub fn definition() -> Definition {
    Definition {
        id: ID.to_string(),
        owner: Owner::Alfred,
        title: crate::i18n::fr("Quelle action de la pastille l’utilisateur demande-t-il ?").to_string(),
        instructions: INSTRUCTIONS.to_string(),
        choices: ACTIONS.iter().map(|(id, name, ..)| (id.to_string(), name.to_string(), String::new())).collect(),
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

/// Les phrases écrites à la main : « @action », puis « langue: phrase|phrase ».
const WRITTEN: &[&str] = &[
    include_str!("actions_depart/recit.txt"),
    include_str!("actions_depart/pastille.txt"),
    include_str!("actions_depart/ordinateur.txt"),
    include_str!("actions_depart/travail.txt"),
    include_str!("actions_depart/agent.txt"),
];

/// Les commandes de l’ordinateur (`desk/phrases.json`), sans les formes mises de côté : (action, langue, phrase). Une forme par
/// phrase, politesses ôtées : la plus courte.
pub(crate) fn desk_phrases() -> &'static [(&'static str, String, String)] {
    static PHRASES: OnceLock<Vec<(&'static str, String, String)>> = OnceLock::new();
    PHRASES.get_or_init(|| {
        let written: serde_json::Value = serde_json::from_str(include_str!("../desk/phrases.json")).unwrap_or_default();
        let mut out = Vec::new();
        for (name, languages) in written.as_object().into_iter().flatten() {
            let action = match name.as_str() {
                "pause" => "music_pause",
                "resume" => "music_resume",
                "next" => "music_next",
                "previous" => "music_previous",
                "open" => "app_open",
                other => other,
            };
            let Some((id, ..)) = ACTIONS.iter().find(|(id, ..)| *id == action) else { continue };
            for (language, list) in languages.as_object().into_iter().flatten().filter_map(|(language, list)| Some((language, list.as_array()?))) {
                let mut kept: BTreeMap<String, &str> = BTreeMap::new();
                for said in list.iter().filter(|entry| entry["cote"] != true).filter_map(|entry| entry["text"].as_str()).filter(|said| !id.starts_with("music_") || crate::pill::orders::names_music(said)) {
                    let shortest = kept.entry(crate::pill::orders::bare(said)).or_insert(said);
                    if said.len() < shortest.len() {
                        *shortest = said;
                    }
                }
                out.extend(kept.into_values().map(|said| (*id, language.clone(), said.to_string())));
            }
        }
        out
    })
}

/// action → langue → phrases.
fn written() -> &'static BTreeMap<String, BTreeMap<String, Vec<String>>> {
    static ALL_WRITTEN: OnceLock<BTreeMap<String, BTreeMap<String, Vec<String>>>> = OnceLock::new();
    ALL_WRITTEN.get_or_init(|| {
        let mut out: BTreeMap<String, BTreeMap<String, Vec<String>>> = BTreeMap::new();
        let mut action = "";
        for line in WRITTEN.iter().flat_map(|file| file.lines()) {
            if let Some(name) = line.strip_prefix('@') {
                action = name.trim();
            } else if let Some((language, phrases)) = line.split_once(':') {
                let list = out.entry(action.to_string()).or_default().entry(language.to_string()).or_default();
                list.extend(phrases.split('|').map(|said| said.trim().to_string()));
            }
        }
        out
    })
}

/// Les politesses se disent devant ou derrière : une phrase sur cinq en porte une, à la place de sa forme nue, pour les
/// apprendre une fois sans rien ajouter.
const POLITE: &[(&str, &str, &str)] = &[
    ("fr", "Alfred, ", ""),
    ("fr", "", " s’il te plaît"),
    ("fr", "ok ", ""),
    ("fr", "", " merci"),
    ("fr", "vas-y, ", ""),
    ("en", "Alfred, ", ""),
    ("en", "", " please"),
    ("de", "", " bitte"),
    ("es", "", " por favor"),
    ("it", "", " per favore"),
];

fn polite(language: &str, at: usize, said: &str) -> String {
    let forms: Vec<_> = POLITE.iter().filter(|(known, ..)| *known == language).collect();
    if at % 5 != 2 || forms.is_empty() {
        return said.to_string();
    }
    let (_, before, after) = forms[(at / 5) % forms.len()];
    format!("{before}{said}{after}")
}

/// Les demandes pour l’agent sont douze fois moins nombreuses que les autres réunies : chacune pèse plus, pour qu’au
/// doute rien ne parte.
const AGENT_WEIGHT: f32 = 8.0;

/// Les phrases de départ, chacune dans une situation où elle se dit.
pub fn starts() -> Vec<Example> {
    ACTIONS
        .iter()
        .flat_map(|(id, .., situations)| {
            let hand = written().get(*id).into_iter().flatten().flat_map(|(language, phrases)| phrases.iter().enumerate().map(move |(at, said)| polite(language, at, said)));
            let desk = desk_phrases().iter().filter(move |(action, ..)| action == id).map(|(.., said)| said.clone());
            hand.chain(desk).enumerate().map(move |(at, said)| Example {
                text: read_text(&said, situations[at % situations.len()]),
                label: id.to_string(),
                source: Source::Depart,
                weight: Source::Depart.weight() * if *id == AGENT { AGENT_WEIGHT } else { 1.0 },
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
    ACTIONS.iter().find(|(known, _, threshold, _)| *known == id && *known != AGENT && confidence >= *threshold).map(|(known, ..)| *known)
}

/// Verrouiller coupe l’utilisateur de son travail : la phrase doit parler de l’ordinateur. « Verrouille la colonne » va
/// à l’agent.
fn names_computer(text: &str) -> bool {
    const COMPUTER: [&str; 24] = [
        "ordi", "ordinateur", "mac", "pc", "poste", "écran", "session", "computer", "screen", "laptop", "rechner", "computers", "bildschirm", "sitzung", "ordenador",
        "pantalla", "sesión", "equipo", "schermo", "sessione", "machine", "bureau", "macbook", "portable",
    ];
    let said = text.lines().next().unwrap_or_default().to_lowercase();
    said.split(|c: char| !c.is_alphanumeric()).any(|word| COMPUTER.contains(&word))
}

/// L’action que Laya lit dans `text` (avec sa situation), si elle est sûre. N’attend jamais plus de [`super::WAIT`] :
/// modèle absent, froid, lent ou en panne, l’agent lit.
pub async fn read(state: &Arc<AppState>, text: &str) -> Option<&'static str> {
    if let Some(label) = crate::blocking::run(|| remembered(state, text)) {
        return confident(&label, 1.0);
    }
    match super::decide_soon(state, ID, text).await {
        Waited::Decided(decided) => {
            log::info!("Action à la voix : « {} » à {:.0} % en {} ms", decided.choice, decided.confidence * 100.0, decided.ms);
            confident(&decided.choice, decided.confidence).filter(|id| decided.served && (*id != "lock" || names_computer(text)))
        }
        Waited::Failed(error) => {
            log::warn!("Action à la voix non lue : {}", error.message);
            None
        }
        Waited::Missing | Waited::Cold(_) | Waited::Slow(_) => None,
    }
}

/// Ce qu’une correction, ou un geste fait par l’agent, a dit de ces mêmes mots sur son poste, quel que soit l’écran.
fn remembered(state: &AppState, text: &str) -> Option<String> {
    let words = |text: &str| store::normal(text.lines().next().unwrap_or_default());
    let said = words(text);
    let examples = super::store(state, ID).ok()?.examples().ok()?;
    let mine: Vec<_> = examples.into_iter().filter(|example| words(&example.text) == said).collect();
    // Le dernier l’emporte, une correction d’abord.
    mine.iter().rev().find(|example| example.source == Source::Correction).or(mine.last()).map(|example| example.label.clone())
}

/// Assez court pour une action.
pub fn is_short(text: &str) -> bool {
    !text.contains('\n') && text.split_whitespace().count() <= MAX_WORDS
}

#[cfg(test)]
#[path = "tests_actions.rs"]
mod tests;
