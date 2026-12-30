//! La couche de décision entre sa voix et les agents (AP-174) : la décision apprise `pastille/action`.
//!
//! Dans l’ordre : les règles écrites (`pill/orders.rs`), puis Laya, puis l’agent. Laya lit la phrase et la situation de
//! l’écran, et dit une action de [`ACTIONS`], ou `agent`. Le numéro et le nom de voix se lisent dans les mots, par le
//! code. Une action impossible sur cet écran ne compte jamais. Devant une question qui attend, seule `pastille/geste`
//! lit (accords).
//!
//! **Livrée apprise** (`actions_tete.bin`, repliée) : apprendre ses phrases de départ prend des minutes. La tête est faite
//! des seules phrases de `actions_depart/` et de `desk/` (`tests_actions.rs`). Une correction de l’utilisateur se retient
//! pour les mêmes mots ; « pas ça » vaut aussi pour une phrase très proche.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Serialize};

use super::calibrate::Calibration;
use super::head::Head;
use super::model::Asked;
use super::store::{self, Example, Report, Source, Trained};
use super::{Definition, Owner, Waited};
use crate::kernel::state::AppState;

pub const ID: &str = "pastille/action";
/// Devant une vidéo ou un son (AP-179) : une autre tête, avec les ordres de la vidéo en plus. Celle de [`ID`] ne change
/// pas d’un octet : sans vidéo, rien ne bouge. Elle n’est pas listée : ce n’est pas une décision de plus pour lui.
pub const VIDEO_ID: &str = "pastille/video";

/// La décision qui lit ce texte, d’après sa situation.
pub fn id_of(text: &str) -> &'static str {
    if text.lines().nth(1).is_some_and(|situation| situation.contains("écran : vidéo")) { VIDEO_ID } else { ID }
}

/// Une action qui n’existe que devant une vidéo.
fn of_video(action: &str) -> bool {
    action.starts_with("video_")
}
/// Au-delà, une demande : elle va à l’agent sans lecture.
const MAX_WORDS: usize = 18;
const INSTRUCTIONS: &str = "Alfred doit-il faire lui-même une action à l’écran, et laquelle ?";
/// Le choix qui n’agit pas.
pub use crate::ai::api::ACTION_AGENT as AGENT;

/// Les situations d’une phrase de départ (voir [`situation`]).
const NOTHING: &str = "[présentation : aucune ; écran : rien ; écoute : non ; discussion : non]";
const WAITING: &str = "[présentation : prête ; écran : rien ; écoute : non ; discussion : non]";
const TELLING: &str = "[présentation : en cours ; écran : contenu ; écoute : non ; discussion : non]";
const PAUSED: &str = "[présentation : en pause ; écran : contenu ; écoute : non ; discussion : non]";
const DONE: &str = "[présentation : finie ; écran : contenu ; écoute : non ; discussion : non]";
const VIEW: &str = "[présentation : aucune ; écran : contenu ; écoute : non ; discussion : non]";
const LISTENING: &str = "[présentation : aucune ; écran : rien ; écoute : oui ; discussion : non]";
const LIVE: &str = "[présentation : aucune ; écran : rien ; écoute : oui ; discussion : oui]";
/// Une vidéo ou un son devant (AP-179).
const PLAYING: &str = "[présentation : aucune ; écran : vidéo en lecture ; écoute : non ; discussion : non]";
const STOPPED: &str = "[présentation : aucune ; écran : vidéo en pause ; écoute : non ; discussion : non]";
const FILM: &str = "[présentation : en cours ; écran : vidéo en lecture ; écoute : non ; discussion : non]";

const VIDEO: &[&str] = &[PLAYING, STOPPED];
const ANY: &[&str] = &[NOTHING, WAITING, VIEW, TELLING];
const TOLD: &[&str] = &[TELLING, PAUSED, DONE];
const SHOWN: &[&str] = &[VIEW, TELLING, PAUSED, DONE];
const ALL: &[&str] = &[NOTHING, WAITING, VIEW, TELLING, PAUSED, DONE, LISTENING, LIVE];

/// Ce que coûte une action faite à tort : son seuil.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Risk {
    /// Sans suite : la page suivante, une pause, le volume, l’heure.
    Light,
    /// Gênant : tout fermer, lancer une écoute, ouvrir une application.
    Annoying,
    /// Fort : verrouiller, arrêter un travail.
    Strong,
}

impl Risk {
    /// Confiance calibrée au moins, réglée sur les phrases mises de côté (`laya_learns_the_actions`).
    pub const fn threshold(self) -> f64 {
        match self {
            Risk::Light => 0.79,
            Risk::Annoying => 0.94,
            Risk::Strong => 0.99,
        }
    }
}

use Risk::{Annoying, Light, Strong};

/// Une action : identifiant, nom montré, risque, situations de ses phrases de départ. En ajouter une : une ligne ici, son
/// ordre dans `of_action`, ses phrases dans `actions_depart/`, ses cas au corpus. Le modèle lit l’identifiant seul : la
/// question reste courte avec cinquante actions.
pub const ACTIONS: &[(&str, &str, Risk, &[&str])] = &[
    ("open", "Ouvrir", Light, &[WAITING, NOTHING]),
    ("start", "Lancer", Light, &[WAITING, PAUSED]),
    ("pause", "Pause", Light, &[TELLING]),
    ("resume", "Continuer", Light, &[PAUSED]),
    ("replay", "Redire", Light, TOLD),
    ("restart", "Recommencer", Light, TOLD),
    ("play", "Diapo", Light, SHOWN),
    ("next", "Suivante", Light, SHOWN),
    ("previous", "Précédente", Light, SHOWN),
    ("close", "Fermer", Light, SHOWN),
    ("reopen", "Rouvrir", Light, &[NOTHING]),
    ("voice", "Voix", Light, TOLD),
    ("live_start", "Discussion", Annoying, &[NOTHING, VIEW]),
    ("live_stop", "Fin de discussion", Annoying, &[LIVE]),
    ("listen_start", "Écouter", Annoying, &[NOTHING, VIEW]),
    ("listen_stop", "Fin d’écoute", Annoying, &[LISTENING]),
    ("stack", "Notifications", Light, ANY),
    ("close_all", "Tout fermer", Annoying, &[VIEW, NOTHING]),
    ("hush", "Se taire", Light, ANY),
    ("meeting_show", "Réunion en grand", Light, &[LISTENING]),
    ("open_app", "Application Alfred", Annoying, ANY),
    ("undo", "Annuler", Annoying, ANY),
    ("running", "Travaux en cours", Light, ALL),
    ("stop_work", "Arrêter le travail", Strong, ALL),
    ("settings", "Réglages", Light, ANY),
    ("volume_up", "Plus fort", Light, ALL),
    ("volume_down", "Moins fort", Light, ALL),
    ("volume_set", "Volume", Light, ALL),
    ("mute", "Couper le son", Annoying, ALL),
    ("unmute", "Remettre le son", Light, ALL),
    ("timer", "Minuteur", Light, ALL),
    ("reminder", "Rappel", Annoying, ALL),
    ("alarms", "Minuteurs en cours", Light, ALL),
    ("cancel", "Annuler un minuteur", Annoying, ALL),
    ("music_pause", "Musique en pause", Light, ALL),
    ("music_resume", "Musique", Light, ALL),
    ("music_next", "Morceau suivant", Light, ALL),
    ("music_previous", "Morceau précédent", Light, ALL),
    ("app_open", "Ouvrir une application", Annoying, ALL),
    ("lock", "Verrouiller", Strong, ALL),
    ("brightness_up", "Plus lumineux", Light, ALL),
    ("brightness_down", "Moins lumineux", Light, ALL),
    ("brightness_set", "Luminosité", Light, ALL),
    ("capture", "Capture d’écran", Light, ALL),
    ("time", "Heure", Light, ALL),
    ("date", "Date", Light, ALL),
    ("battery", "Batterie", Light, ALL),
    ("next_event", "Prochain rendez-vous", Light, ALL),
    ("silence", "Silence", Annoying, ALL),
    ("silence_end", "Fin du silence", Light, ALL),
    ("video_forward", "Avancer la vidéo", Light, VIDEO),
    ("video_back", "Reculer la vidéo", Light, VIDEO),
    ("video_seek", "Aller à un instant", Light, VIDEO),
    ("video_rewatch", "Revoir le passage", Light, VIDEO),
    ("video_show", "Revenir à la présentation", Light, &[PLAYING, STOPPED, FILM]),
    (AGENT, "Agent", Strong, ALL),
];

pub fn definition() -> Definition {
    defined(false)
}

pub fn video_definition() -> Definition {
    defined(true)
}

fn defined(video: bool) -> Definition {
    Definition {
        id: if video { VIDEO_ID } else { ID }.to_string(),
        owner: Owner::Alfred,
        title: crate::kernel::i18n::fr("Quelle action de la pastille l’utilisateur demande-t-il ?").to_string(),
        instructions: INSTRUCTIONS.to_string(),
        choices: ACTIONS.iter().filter(|(id, ..)| video || !of_video(id)).map(|(id, name, ..)| (id.to_string(), name.to_string(), String::new())).collect(),
        rest: AGENT,
    }
}

/// La phrase et la situation, telles que le modèle les lit.
pub fn read_text(said: &str, situation: &str) -> String {
    format!("{said}\n{situation}")
}

/// La situation, toujours dans la même forme. `tale` : `None` (aucune), ou « prête », « en cours », « en pause », « finie ».
/// `video` : une vidéo ou un son est devant, en lecture ou non.
pub fn situation(tale: Option<&str>, shown: bool, video: Option<bool>, listening: bool, live: bool) -> String {
    let yes = |on: bool| if on { "oui" } else { "non" };
    let screen = match video {
        Some(true) => "vidéo en lecture",
        Some(false) => "vidéo en pause",
        None if shown => "contenu",
        None => "rien",
    };
    format!("[présentation : {} ; écran : {screen} ; écoute : {} ; discussion : {}]", tale.unwrap_or("aucune"), yes(listening), yes(live))
}

/// Les phrases écrites à la main : « @action », puis « langue: phrase|phrase ».
const WRITTEN: &[&str] = &[
    include_str!("actions_depart/recit.txt"),
    include_str!("actions_depart/pastille.txt"),
    include_str!("actions_depart/ordinateur.txt"),
    include_str!("actions_depart/travail.txt"),
    include_str!("actions_depart/agent.txt"),
    include_str!("actions_depart/varie.txt"),
    include_str!("actions_depart/varie_langues.txt"),
    include_str!("actions_depart/contraste.txt"),
    include_str!("actions_depart/video.txt"),
];

/// Les demandes qui ressemblent à un ordre de la vidéo : apprises seulement devant elle (AP-179).
const VIDEO_TRAPS: &str = include_str!("actions_depart/video_pieges.txt");

/// Devant une vidéo, les ordres d’avant se disent aussi : une phrase sur `every` s’y apprend en plus, sans déplacer
/// les siennes.
const ALSO_BEFORE_A_VIDEO: &[(&str, usize, &[&str])] = &[
    ("pause", 2, &[PLAYING]),
    ("resume", 2, &[STOPPED]),
    ("start", 4, &[STOPPED]),
    ("next", 4, VIDEO),
    ("previous", 4, VIDEO),
    ("close", 4, VIDEO),
    ("hush", 6, &[PLAYING]),
    ("volume_up", 6, &[PLAYING]),
    ("volume_down", 6, &[PLAYING]),
    ("mute", 6, &[PLAYING]),
    (AGENT, 8, VIDEO),
];

/// Les commandes de l’ordinateur (`desk/phrases.json`), sans les formes mises de côté : (action, langue, phrase). Une forme par
/// phrase, politesses ôtées : la plus courte.
pub(crate) fn desk_phrases() -> &'static [(&'static str, String, String)] {
    static PHRASES: OnceLock<Vec<(&'static str, String, String)>> = OnceLock::new();
    PHRASES.get_or_init(|| {
        let written: serde_json::Value = serde_json::from_str(include_str!("../../desk/phrases.json")).unwrap_or_default();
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
                for said in list.iter().filter(|entry| entry["cote"] != true).filter_map(|entry| entry["text"].as_str()).filter(|said| !id.starts_with("music_") || crate::pill::api::names_music(said)) {
                    let shortest = kept.entry(crate::pill::api::bare(said)).or_insert(said);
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

/// Les phrases de départ : (action, langue, phrase dite). À la main d’abord, puis celles des commandes de l’ordinateur.
pub(crate) fn phrases() -> Vec<(&'static str, &'static str, String)> {
    ACTIONS
        .iter()
        .flat_map(|(id, ..)| {
            let hand = written().get(*id).into_iter().flatten().flat_map(move |(language, phrases)| {
                phrases.iter().enumerate().map(move |(at, said)| (*id, language.as_str(), polite(language, at, said)))
            });
            let desk = desk_phrases().iter().filter(move |(action, ..)| action == id).map(move |(_, language, said)| (*id, language.as_str(), said.clone()));
            hand.chain(desk)
        })
        .collect()
}

/// La situation où cette phrase s’apprend : tirée de ses mots, pour qu’ajouter des phrases n’en déplace aucune autre.
fn situation_of(action: &str, said: &str) -> &'static str {
    let situations = ACTIONS.iter().find(|(id, ..)| *id == action).map_or(ALL, |action| action.3);
    pick(situations, said)
}

fn pick(situations: &[&'static str], said: &str) -> &'static str {
    use sha2::Digest;
    situations[usize::from(sha2::Sha256::digest(said.as_bytes())[0]) % situations.len()]
}

/// Les phrases apprises aussi devant une vidéo : (action, phrase, situation).
fn before_a_video() -> Vec<(&'static str, String, &'static str)> {
    let phrases = phrases();
    let mut out = Vec::new();
    for (action, every, situations) in ALSO_BEFORE_A_VIDEO {
        let also = phrases.iter().filter(|(id, ..)| id == action).step_by(*every);
        out.extend(also.map(|(id, _, said)| (*id, said.clone(), pick(situations, said))));
    }
    let traps = VIDEO_TRAPS.lines().filter_map(|line| line.split_once(':')).flat_map(|(_, said)| said.split('|'));
    out.extend(traps.map(str::trim).map(|said| (AGENT, said.to_string(), pick(VIDEO, said))));
    out
}

/// Les phrases de départ, chacune dans une situation où elle se dit.
pub fn starts() -> Vec<Example> {
    let said = phrases().into_iter().filter(|(id, ..)| !of_video(id));
    said.map(|(id, _, said)| start(id, situation_of(id, &said), &said)).collect()
}

/// Celles de la tête d’une vidéo : toutes, puis des phrases d’avant redites devant elle.
pub fn video_starts() -> Vec<Example> {
    let said = phrases().into_iter().map(|(id, _, said)| start(id, situation_of(id, &said), &said));
    said.chain(before_a_video().into_iter().map(|(id, said, situation)| start(id, situation, &said))).collect()
}

fn start(id: &str, situation: &str, said: &str) -> Example {
    Example {
        text: read_text(said, situation),
        label: id.to_string(),
        source: Source::Depart,
        weight: Source::Depart.weight() * if id == AGENT { AGENT_WEIGHT } else { 1.0 },
        at: 0,
    }
}

/// La tête livrée avec l’application : repliée, au format court de [`pack`].
pub fn shipped() -> Option<Trained> {
    unpack(include_bytes!("actions_tete.bin"))
}

pub fn shipped_video() -> Option<Trained> {
    unpack(include_bytes!("actions_tete_video.bin"))
}

const MAGIC: &[u8] = b"ALFT1\n";

/// Ce qui n’est pas un nombre de la tête, en JSON, devant ses nombres.
#[derive(Serialize, Deserialize)]
struct Packed {
    asked: Asked,
    calibration: Option<Calibration>,
    report: Report,
    labels: Vec<String>,
    width: usize,
}

/// Une tête repliée en octets : marque, taille du JSON, JSON, puis `mu`, `sd`, `b` et `w`, en `f32` petit-boutistes.
#[cfg(test)]
pub(crate) fn pack(trained: &Trained) -> Vec<u8> {
    let head = trained.head.as_ref().expect("tête").folded();
    let meta = Packed { asked: trained.asked.clone(), calibration: trained.calibration.clone(), report: trained.report.clone(), labels: head.labels.clone(), width: head.width };
    let meta = serde_json::to_vec(&meta).expect("JSON");
    let mut out = MAGIC.to_vec();
    out.extend((meta.len() as u32).to_le_bytes());
    out.extend(meta);
    out.extend([&head.mu, &head.sd, &head.b, &head.w].into_iter().flatten().flat_map(|value| value.to_le_bytes()));
    out
}

/// `None` : illisible.
fn unpack(bytes: &[u8]) -> Option<Trained> {
    let rest = bytes.strip_prefix(MAGIC)?;
    let (size, rest) = rest.split_first_chunk::<4>()?;
    let (meta, numbers) = rest.split_at_checked(u32::from_le_bytes(*size) as usize)?;
    let Packed { asked, calibration, report, labels, width } = serde_json::from_slice(meta).ok()?;
    let classes = labels.len();
    let values: Vec<f32> = numbers.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    if numbers.len() != 4 * values.len() || values.len() != 2 * width + classes + width * classes {
        return None;
    }
    let (mu, values) = values.split_at(width);
    let (sd, values) = values.split_at(width);
    let (b, w) = values.split_at(classes);
    let head = Head { labels, width, axes: 0, mu: mu.to_vec(), sd: sd.to_vec(), c: Vec::new(), p: Vec::new(), s: Vec::new(), w: w.to_vec(), b: b.to_vec(), near: Vec::new(), near_of: Vec::new() };
    Some(Trained { asked, head: Some(head), calibration, report })
}

/// L’action d’une réponse calibrée, si sa confiance suffit. `None` : l’agent.
pub fn confident(id: &str, confidence: f64) -> Option<&'static str> {
    ACTIONS.iter().find(|(known, _, risk, _)| *known == id && *known != AGENT && confidence >= risk.threshold()).map(|(known, ..)| *known)
}

/// Ce que la situation permet, sans rien interdire qu’elle ne sait pas : les cartes empilées n’y sont pas. La pastille
/// vérifie ensuite ([`Pill::applies`]).
pub fn possible(action: &str, situation: &str) -> bool {
    let holds = |part: &str| situation.contains(part);
    let told = !holds("présentation : aucune");
    let video = holds("écran : vidéo");
    let shown = video || holds("écran : contenu");
    match action {
        "pause" => holds("présentation : en cours") || holds("vidéo en lecture"),
        "resume" => told && !holds("présentation : prête") || holds("vidéo en pause"),
        "restart" | "voice" => told || holds("écran : contenu"),
        "start" => told || video,
        "play" => shown,
        "open" => !shown || holds("écoute : oui"),
        id if id.starts_with("video_") => video,
        "meeting_show" | "listen_stop" => holds("écoute : oui"),
        "live_stop" => holds("discussion : oui"),
        "live_start" => holds("discussion : non"),
        _ => true,
    }
}

/// Part au moins sur les actions possibles : en dessous, Laya pensait à autre chose, et ce qui reste n’est que du bruit.
const MIN_POSSIBLE: f64 = 0.2;

/// Le choix sur les seules actions possibles : une action impossible n’est jamais choisie, et sa probabilité ne pèse pas
/// sur les autres. Rend le choix et sa confiance ; [`AGENT`] au doute.
pub fn choose<'a>(probabilities: impl IntoIterator<Item = (&'a str, f64)>, situation: &str) -> (&'static str, f64) {
    let mut best = (AGENT, 0.0);
    let mut total = 0.0;
    for (label, probability) in probabilities {
        let Some((id, ..)) = ACTIONS.iter().find(|(id, ..)| *id == label) else { continue };
        if possible(id, situation) {
            total += probability;
            if probability > best.1 {
                best = (*id, probability);
            }
        }
    }
    if total < MIN_POSSIBLE {
        return (AGENT, 0.0);
    }
    (best.0, best.1 / total)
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
    if let Some(label) = crate::kernel::blocking::run(|| remembered(state, text)) {
        return confident(&label, 1.0);
    }
    let id = id_of(text);
    match super::decide_soon(state, id, text).await {
        Waited::Decided(decided) => {
            let situation = text.lines().nth(1).unwrap_or_default();
            let (choice, confidence) = choose(decided.probabilities.iter().map(|(label, p)| (label.as_str(), p.as_f64().unwrap_or_default())), situation);
            log::info!("Action à la voix : « {choice} » à {:.0} % en {} ms", confidence * 100.0, decided.ms);
            let action = confident(choice, confidence).filter(|id| decided.served && (*id != "lock" || names_computer(text)))?;
            (!crate::kernel::blocking::run(|| corrected_nearby(state, id, text))).then_some(action)
        }
        Waited::Failed(error) => {
            log::warn!("Action à la voix non lue : {}", error.message);
            None
        }
        Waited::Missing | Waited::Cold(_) | Waited::Slow(_) => None,
    }
}

/// Ressemblance au moins entre deux lectures pour qu’une correction vaille pour l’autre (mesurée, AP-177).
const NEAR_WORDS: f64 = 0.85;

/// Une correction « pas ça » vaut aussi pour une phrase très proche : leurs lectures, déjà faites, se ressemblent. Elle ne
/// va que vers l’agent : rapprocher ne fait jamais agir.
fn corrected_nearby(state: &AppState, id: &str, text: &str) -> bool {
    let near = || -> crate::kernel::error::AppResult<bool> {
        let Some(trained) = super::trained(state, id)? else { return Ok(false) };
        let Some(head) = trained.head.as_ref() else { return Ok(false) };
        let scaled = |text: &str| -> crate::kernel::error::AppResult<Option<Vec<f32>>> {
            Ok(super::kept_read(state, id, &store::read_key(&trained.asked, text))?.and_then(|kept| head.scaled(&kept.features).ok()))
        };
        let Some(said) = scaled(text)? else { return Ok(false) };
        for example in super::store(state, id)?.examples()? {
            if example.source == Source::Correction && example.label == AGENT && scaled(&example.text)?.is_some_and(|other| likeness(&said, &other) >= NEAR_WORDS) {
                return Ok(true);
            }
        }
        Ok(false)
    };
    near().unwrap_or_else(|error| {
        log::warn!("Action à la voix : corrections illisibles ({})", error.message);
        false
    })
}

/// Cosinus de deux lectures réduites.
fn likeness(a: &[f32], b: &[f32]) -> f64 {
    let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| f64::from(x * y)).sum::<f64>();
    dot(a, b) / (dot(a, a) * dot(b, b)).sqrt().max(1e-12)
}

/// Ce qu’une correction, ou un geste fait par l’agent, a dit de ces mêmes mots sur son poste, quel que soit l’écran.
fn remembered(state: &AppState, text: &str) -> Option<String> {
    // Les politesses ôtées : « avance donc, s’il te plaît » est la même demande.
    let words = |text: &str| crate::pill::api::bare(&store::normal(text.lines().next().unwrap_or_default()));
    let said = words(text);
    let examples: Vec<Example> = [ID, VIDEO_ID].iter().filter_map(|id| super::store(state, id).ok()?.examples().ok()).flatten().collect();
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
