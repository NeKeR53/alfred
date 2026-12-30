//! Les ordres d’affichage (AP-171) : « va à la diapo 4 », « ferme ça », « arrête le récit », « écoute la réunion ».
//!
//! Une seule liste ([`Order`]), une seule lecture ([`read`], pure, sans modèle) et une seule exécution
//! ([`Pill::apply`], puis les effets). Les mots dits ou tapés à la pastille, la saisie du fil d’Alfred et l’outil
//! `screen` passent tous par là.
//!
//! La lecture a un vocabulaire fermé : **chaque mot de la phrase doit être expliqué**, sinon ce n’est pas un ordre et la
//! phrase part au modèle. Une négation, une question, une condition, une heure ou un tiers nommé sont des mots que le
//! vocabulaire n’a pas. Les règles existantes (`gestures::ruled`, accords, noms de voix) passent d’abord.

use std::sync::Arc;

use serde_json::{json, Value};

use super::consent;
use super::questions::{self, Browse, Question, SpokenPreview};
use super::{contents, gestures, hearing, live, media_words, player, tell, Effect, Phase, Pill, Surface};
use crate::error::{AppError, AppResult};
use crate::desk::api::Desk;
use super::ties::laya;
use crate::ai::api::{Source, ACTION_AGENT};
use crate::state::AppState;
use crate::voice::api::LibraryVoice;
use crate::voice::api as library;
use super::viewer::Kind;

/// Ce que « ferme » vise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Front {
    /// Ce qui est devant, quoi que ce soit.
    Any,
    /// La vue en grand (« la fenêtre ») : contenu, réunion ou pile.
    View,
    Card,
    Message,
    Meeting,
}

/// Un ordre d’affichage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Order {
    Next,
    Previous,
    First,
    Last,
    /// Une page, ou le contenu de ce rang, à partir de 1.
    Page(usize),
    /// Le contenu de ce nom ou de cet identifiant (outil `screen`).
    Show(String),
    Pause,
    /// « Reprends », « continue ».
    Resume,
    /// La présentation depuis sa première diapo.
    Restart,
    /// La diapo de devant, depuis son premier mot (« recommence », « redis ça »).
    Replay,
    /// « Lance » : le récit montré, ou l’annonce qui attend.
    Start,
    /// « Stop » : met le récit en pause, ou coupe la voix.
    Stop,
    /// Le récit s’arrête et la vue se ferme.
    StopTale,
    /// L’annonce qui attend s’ouvre.
    Open,
    /// Ce qui vient d’être fermé revient.
    Reopen,
    Close(Front),
    CloseAll,
    ShowStack,
    Hush,
    ListenStart,
    ListenStop,
    /// La réunion en cours, en grand.
    ShowMeeting,
    /// La conversation vocale continue commence, ou s’arrête.
    StartConversation,
    StopConversation,
    /// Le récit repart avec cette voix de la bibliothèque (« avec ma voix »).
    Retell(String),
    OpenApp { conversation: bool },
    /// Une commande de l’ordinateur (`desk/`, AP-175).
    Desk(Desk),
    /// Défait la dernière commande qui se défait.
    Undo,
    /// « Qu’est-ce qui tourne ? »
    Running,
    /// Arrête le seul travail en cours.
    StopWork,
    Settings,
    /// Lancer le son ou la vidéo de devant (AP-179).
    Play,
    /// « Remets ce passage » : dix secondes en arrière, et ça lit.
    Rewatch,
    /// Cet instant, en secondes.
    SeekTo(u32),
    /// Avancer ou reculer de tant de secondes.
    Skip(i32),
    SeekEnd,
    /// Quitter la vidéo pour les diapos : celle du lien, ou l’étape suivante du récit.
    BackToShow,
    /// La vidéo liée sur la page de devant.
    LinkedVideo,
    /// Un fait à dire sous la barre, sans voix (la fin dépassée).
    Notice(String),
}

/// Un ordre lu dans des mots.
#[derive(Debug, Clone, PartialEq)]
pub struct Read {
    pub order: Order,
    /// Les mots nomment leur objet (« la diapo », « le récit ») : ils valent aussi sans rien à l’écran.
    pub named: bool,
}

/// Mots au plus, politesses ôtées.
const MAX_WORDS: usize = 8;

/// Politesses et tours qui ne changent pas l’ordre. Les plus longs d’abord.
pub(super) const POLITE: &[&str] = &[
    "est ce que tu peux", "s il te plait", "s il vous plait", "tu veux bien", "vous pouvez", "tu peux", "vas y", "allez y", "du coup", "can you",
    "por favor", "per favore", "please", "thanks", "thank you", "merci", "bitte", "danke", "gracias", "grazie", "stp", "svp", "alfred", "allez",
    "okay", "ok", "juste", "alors", "donc", "maintenant", "bon", "now", "go fais le", "fais le", "fais ca", "let s",
];

/// Tours de plusieurs mots, lus comme un seul.
const IDIOMS: &[(&str, &str)] = &[
    ("ce que tu viens de fermer", "lastclosed"),
    ("ce que je viens de fermer", "lastclosed"),
    ("ce que j ai ferme", "lastclosed"),
    ("ce que tu as ferme", "lastclosed"),
    ("what i closed", "lastclosed"),
    ("depuis le debut", "depuis"),
    ("from the beginning", "depuis"),
    ("conversation continue", "conversation continu"),
    ("discussion continue", "conversation continu"),
    ("continuous conversation", "conversation continu"),
    ("conversacion continua", "conversacion continu"),
    ("conversazione continua", "conversazione continu"),
    ("en continu", "continu"),
    ("de continu", "continu"),
    ("de manera continua", "continu"),
    ("in continuo", "continu"),
    ("conversation vocale", "conversation"),
    ("d apres", "suivante"),
    ("d avant", "precedente"),
    ("en arriere", "precedente"),
    ("vuelve atras", "precedente"),
    ("torna indietro", "precedente"),
    ("go back", "precedente"),
    ("en grand", "grand"),
    ("full screen", "grand"),
    ("en cours", "cours"),
    ("tais toi", "tais"),
    ("shut up", "tais"),
    ("be quiet", "tais"),
    ("sei still", "tais"),
    ("stop talking", "tais"),
    ("de parler", "parler"),
    ("start over", "restart"),
    ("mach weiter", "machweiter"),
    ("hor auf", "arrete"),
    ("deja de", "arrete"),
    ("smetti di", "arrete"),
    ("show me", "show"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Word {
    // Verbes.
    Go,
    Advance,
    Back,
    Show,
    Open,
    Reopen,
    Close,
    Stop,
    Cut,
    Pause,
    Resume,
    /// « Recommence », « depuis le début ».
    Restart,
    /// « Redis », « répète ».
    Again,
    Start,
    Record,
    Put,
    /// « Écoute », « écouter », « enregistrement » : verbe ou nom.
    Listen,
    Hush,
    // Places.
    Next,
    Previous,
    First,
    Last,
    // Objets.
    Slide,
    Tale,
    Window,
    Card,
    Message,
    Meeting,
    Voice,
    Speech,
    Conversation,
    /// « En continu » : la conversation vocale.
    Continuous,
    /// « On discute ».
    Talk,
    Stack,
    Announce,
    It,
    All,
    LastClosed,
    // Liaisons.
    Article,
    Glue,
}

const WORDS: &[(Word, &str)] = &[
    (Word::Go, "passe passer passes passez va aller go passa pasa"),
    (Word::Advance, "avance avancer avancez avanti"),
    (Word::Back, "reviens revenir revenez retour recule reculer retourne retourner"),
    (Word::Talk, "discute discutons discuter talk parlons hablemos parliamo reden"),
    (Word::Continuous, "continu continuous fortlaufende fortlaufend dauergesprach"),
    (Word::Show, "montre montrer montrez affiche afficher affichez show zeig zeige muestra mostra voir"),
    (Word::Open, "ouvre ouvrir ouvrez open offne abre apri"),
    (Word::Reopen, "rouvre rouvrir reouvre reouvrir reopen"),
    (Word::Close, "ferme fermer fermez cache cacher range ranger close hide schliess schliesse schliessen cierra cierrala chiudi"),
    (Word::Stop, "arrete arreter arretez stoppe stopper stop stopp termine terminer terminez end ferma para deten"),
    (Word::Cut, "coupe couper coupez mute"),
    (Word::Pause, "pause pausa pose"),
    (Word::Resume, "reprends reprend repren reprendre reprenez continue continuer continuez continua poursuis poursuivre enchaine resume riprendi sigue fortsetzen machweiter"),
    (Word::Restart, "recommence recommencer recommencez restart depuis"),
    (Word::Again, "redis redit redire repete repeter"),
    (Word::Start, "joue jouer lance lancer lancez demarre demarrer relance relancer commence commencer start starte inicia inicia avvia"),
    (Word::Record, "enregistre enregistrer record"),
    (Word::Put, "mets mettre met mettez fais faire fait pon metti mach"),
    (Word::Listen, "ecoute ecouter enregistrement listen listening recording escucha escuchar ascolta ascoltare hor zuzuhoren"),
    (Word::Hush, "tais silence chut silencio silenzio zitto callate ruhe"),
    (Word::Next, "suivant suivante suivent prochain prochaine next siguiente prossima nachste weiter"),
    (Word::Previous, "precedent precedente previous anterior zuruck vorherige"),
    (Word::First, "premier premiere first debut"),
    (Word::Last, "dernier derniere last fin latest"),
    (Word::Slide, "diapo diapos diapositive diapositives diapositiva slide slides page pages planche folie"),
    (Word::Tale, "recit presentation histoire narration expose"),
    (Word::Window, "fenetre fenetres vue window ventana finestra"),
    (Word::Card, "carte"),
    (Word::Message, "message"),
    (Word::Meeting, "reunion meeting besprechung riunione"),
    (Word::Voice, "voix voice"),
    (Word::Speech, "parler talking"),
    (Word::Conversation, "conversation discussion conversacion conversazione unterhaltung gesprach dauergesprach"),
    (Word::Stack, "pile stack notification notifications notif notifs"),
    (Word::Announce, "annonce announcement"),
    (Word::It, "ca cela it das"),
    (Word::All, "tout toutes tous all alles todo tutto everything"),
    (Word::LastClosed, "lastclosed"),
    (Word::Article, "le la les l un une the der die den el lo il celui celle"),
    (Word::Glue, "de du des d a au aux en moi me m nous te t sur cette ce ces mon ma mes ta tes ton to my your that this dem zu ein eine di da in numero number cours grand current auf on una"),
];

/// Longs, ils gardent leur sens à une lettre près (`consent::close`). Jamais un verbe.
const NEAR: &[(Word, &str)] = &[
    (Word::Next, "suivante prochaine"),
    (Word::Previous, "precedent precedente"),
    (Word::Tale, "presentation"),
    (Word::Slide, "diapositive diapositives"),
    (Word::Stack, "notifications"),
];

fn number(word: &str) -> Option<usize> {
    const MORE: [&str; 11] = ["dix", "onze", "douze", "treize", "quatorze", "quinze", "seize", "vingt", "ten", "eleven", "twelve"];
    const VALUES: [usize; 11] = [10, 11, 12, 13, 14, 15, 16, 20, 10, 11, 12];
    gestures::rank_of(word, 10_000).or_else(|| MORE.iter().position(|known| *known == word).map(|at| VALUES[at]))
}

fn kind(word: &str) -> Option<Word> {
    let exact = WORDS.iter().find(|(_, words)| words.split(' ').any(|known| known == word)).map(|(kind, _)| *kind);
    exact.or_else(|| {
        (word.chars().count() >= 7)
            .then(|| NEAR.iter().find(|(_, words)| words.split(' ').any(|known| consent::close(known, word))))
            .flatten()
            .map(|(kind, _)| *kind)
    })
}

/// Les mots sans politesses, tours remplacés.
fn bare_words(text: &str) -> Vec<String> {
    let words = consent::plain(text);
    let mut out: Vec<String> = Vec::new();
    let mut at = 0;
    let starts = |at: usize, phrase: &str| {
        let length = phrase.split(' ').count();
        (words.len() >= at + length && phrase.split(' ').zip(&words[at..]).all(|(expected, word)| expected == word)).then_some(length)
    };
    while at < words.len() {
        if let Some((length, token)) = IDIOMS.iter().find_map(|(phrase, token)| starts(at, phrase).map(|length| (length, *token))) {
            out.extend(token.split(' ').map(str::to_string));
            at += length;
        } else if let Some(length) = POLITE.iter().find_map(|phrase| starts(at, phrase)) {
            at += length;
        } else {
            out.push(words[at].clone());
            at += 1;
        }
    }
    out
}

/// Les mots sans politesses, pour relire un nom (« tu peux me montrer la photo de Boris »).
pub(crate) fn bare(text: &str) -> String {
    bare_words(text).join(" ")
}

/// Ce qui précède une voix : « avec ma voix », « mit meiner Stimme ».
const WITH: &[&str] = &["avec", "with", "mit", "con"];

/// « Avec ma voix », « avec la voix de Claire » : la voix de la bibliothèque nommée, et les mots sans elle.
fn voiced(text: &str, voices: &[LibraryVoice]) -> Option<(String, String)> {
    let words = consent::plain(text);
    let at = words.iter().position(|word| WITH.contains(&word.as_str()))?;
    let end = (at + 2..=words.len().min(at + 7)).rev().find(|end| library::named(voices, &words[at + 1..*end].join(" ")).is_some())?;
    let rest = [&words[..at], &words[end..]].concat().join(" ");
    Some((words[at + 1..end].join(" "), rest))
}

/// L’ordre que ces mots donnent, s’ils n’en disent pas plus. `voices` : la bibliothèque, pour « avec ma voix ». Deux
/// membres de phrase qui disent le même ordre comptent pour un (« Reviens au début, relance la slide 1 »).
pub fn read(text: &str, voices: &[LibraryVoice]) -> Option<Read> {
    read_one(text, voices).or_else(|| said_twice(text, voices)).or_else(|| listed(text).map(|order| Read { order, named: true }))
}

/// Les ordres hors écran qui se disent d’une façon fixe : la phrase entière, politesses ôtées, est au catalogue
/// (`desk/phrases.json`, sans les formes mises de côté). Les chiffres sont lus dans les mots.
const LISTED: &[(&str, &str)] = &[
    ("undo", "annule|annule ca|defais ca|undo|undo that|ruckgangig|deshaz|annulla"),
    ("running", "qu est ce qui tourne|what s running|was lauft|que esta en marcha|cosa sta girando"),
    ("stop_work", "arrete ce travail|arrete la tache|stop this job|stopp diese arbeit|deten este trabajo|ferma questo lavoro"),
    ("settings", "ouvre les reglages|ouvre les parametres|open the settings|offne die einstellungen|abre los ajustes|apri le impostazioni"),
];

fn shape(text: &str) -> String {
    bare_words(text).iter().map(|word| if word.chars().all(|c| c.is_ascii_digit()) { "#" } else { word }).collect::<Vec<_>>().join(" ")
}

fn listed(text: &str) -> Option<Order> {
    static TABLE: std::sync::OnceLock<std::collections::HashMap<String, &'static str>> = std::sync::OnceLock::new();
    if text.contains(['?', '？', '¿']) && !LISTED.iter().any(|(_, phrases)| phrases.split('|').any(|known| known == shape(text))) {
        // Une question n’agit que si la commande en est une (heure, batterie, agenda).
        let asked = TABLE.get()?.get(&shape(text))?;
        return ["alarms", "time", "date", "battery", "next_event"].contains(asked).then(|| of_action(asked, text, &[])).flatten();
    }
    let table = TABLE.get_or_init(|| {
        let mut table: std::collections::HashMap<String, &'static str> =
            laya().desk_phrases().iter().map(|(action, _, said)| (shape(said), *action)).collect();
        for (action, phrases) in LISTED {
            table.extend(phrases.split('|').map(|said| (said.to_string(), *action)));
        }
        table
    });
    of_action(table.get(&shape(text))?, text, &[])
}

fn said_twice(text: &str, voices: &[LibraryVoice]) -> Option<Read> {
    let clauses: Vec<&str> = text.split([',', '.', ';', '!']).filter(|clause| !bare_words(clause).is_empty()).collect();
    if clauses.len() < 2 || text.contains(['?', '？', '¿']) {
        return None;
    }
    let mut reads = clauses.iter().map(|clause| read_one(clause, voices)).collect::<Option<Vec<_>>>()?;
    // « Stop, reviens au début » : le dernier état voulu l’emporte sur l’arrêt demandé d’abord.
    let goes_on = |read: &Read| matches!(read.order, Order::First | Order::Replay | Order::Page(_));
    if let Some(at) = reads.iter().position(goes_on) {
        let later = reads.split_off(at);
        reads.retain(|read| !matches!(read.order, Order::Stop | Order::Pause));
        reads.extend(later);
    }
    let (first, named) = (reads[0].order.clone(), reads.iter().any(|read| read.named));
    if reads.iter().all(|read| read.order == first) {
        return Some(Read { order: first, named });
    }
    // Revenir au début et redire la même diapo : un seul geste, le plus précis.
    let mut page = None;
    for read in &reads {
        match read.order {
            Order::First | Order::Replay => {}
            Order::Page(number) if page.is_none_or(|known| known == number) => page = Some(number),
            _ => return None,
        }
    }
    let first = reads.iter().any(|read| read.order == Order::First);
    Some(Read { order: page.map_or(if first { Order::First } else { Order::Replay }, Order::Page), named })
}

fn read_one(text: &str, voices: &[LibraryVoice]) -> Option<Read> {
    if text.contains(['?', '？', '¿']) || text.chars().count() > 160 {
        return None;
    }
    if let Some((voice, rest)) = voiced(text, voices) {
        // Seul un récit se redit avec une autre voix.
        let order = read_one(&rest, &[]).map(|read| read.order);
        // Seuls, les mots nomment la voix (« avec ma voix ») : « avec Claire » répond peut-être à autre chose.
        let alone = voice.split(' ').any(|word| kind(word) == Some(Word::Voice)) && bare_words(&rest).iter().all(|word| kind(word) == Some(Word::Article));
        let tells = matches!(order, Some(Order::Start | Order::Restart | Order::Replay | Order::Resume)) || alone;
        return tells.then(|| Read { order: Order::Retell(voice), named: true });
    }
    // « Ouvre l’application » : sa règle a ses propres mots (AP-149).
    if let Some(app) = contents::asks_app(text) {
        return Some(Read { order: Order::OpenApp { conversation: app == contents::AppAsk::Conversation }, named: true });
    }
    let words = bare_words(text);
    if words.is_empty() || words.len() > MAX_WORDS {
        return None;
    }
    let (mut said, mut numbers) = (Vec::new(), Vec::new());
    for word in &words {
        // « Sa » n’est que la fin de « ferme ça » mal transcrit.
        if word == "sa" && said.contains(&Word::Close) {
            said.push(Word::It);
            continue;
        }
        match kind(word) {
            Some(kind) => said.push(kind),
            None => numbers.push(number(word)?),
        }
    }
    if numbers.len() > 1 {
        return None;
    }
    let mut order = meant(&said, numbers.first().copied())?;
    // « Lance », « relance la présentation » : depuis son début.
    if order == Order::Start && said.contains(&Word::Tale) {
        order = Order::Restart;
    }
    const OBJECTS: &[Word] = &[Word::Slide, Word::Tale, Word::Stack, Word::Voice, Word::Listen, Word::Meeting, Word::Conversation, Word::Announce, Word::Window];
    Some(Read { named: said.iter().any(|word| OBJECTS.contains(word)), order })
}

fn meant(said: &[Word], number: Option<usize>) -> Option<Order> {
    use Word as W;
    let has = |word: W| said.contains(&word);
    let any = |words: &[W]| words.iter().any(|word| has(*word));
    // Rien d’autre que ces mots, liaisons comprises.
    let only = |allowed: &[W]| said.iter().all(|word| matches!(word, W::Article | W::Glue) || allowed.contains(word));
    let article = has(W::Article);
    if number.is_none() {
        if has(W::Hush) && only(&[W::Hush, W::Voice]) {
            return Some(Order::Hush);
        }
        if any(&[W::Cut, W::Stop]) && any(&[W::Voice, W::Speech]) && only(&[W::Cut, W::Stop, W::Voice, W::Speech]) {
            return Some(Order::Hush);
        }
        // L’écoute : une forme complète et nette seulement.
        if any(&[W::Listen, W::Record]) {
            if has(W::Listen) && any(&[W::Stop, W::Cut]) && only(&[W::Listen, W::Stop, W::Cut, W::Meeting]) {
                return Some(Order::ListenStop);
            }
            let asked = has(W::Start) && has(W::Listen) || has(W::Meeting);
            if asked && only(&[W::Listen, W::Record, W::Start, W::Meeting]) {
                return Some(Order::ListenStart);
            }
            return None;
        }
        if any(&[W::Conversation, W::Continuous, W::Talk]) {
            let among = [W::Conversation, W::Continuous, W::Talk, W::Stop, W::Close, W::Start, W::Go];
            if !only(&among) {
                return None;
            }
            if any(&[W::Stop, W::Close]) {
                return (has(W::Conversation) && !any(&[W::Start, W::Go])).then_some(Order::StopConversation);
            }
            // La commencer se dit en entier : « en continu ».
            return (has(W::Continuous) && any(&[W::Start, W::Go, W::Talk])).then_some(Order::StartConversation);
        }
        if any(&[W::Reopen, W::LastClosed]) {
            return only(&[W::Reopen, W::Open, W::Show, W::LastClosed, W::Window, W::Tale, W::It, W::Meeting]).then_some(Order::Reopen);
        }
        if has(W::Pause) {
            return only(&[W::Pause, W::Put, W::Tale, W::It, W::Resume]).then_some(Order::Pause).filter(|_| !has(W::Resume) || said.len() < 4);
        }
        if any(&[W::Restart, W::Again]) || has(W::First) && any(&[W::Resume, W::Start]) {
            let order = if has(W::Tale) { Order::Restart } else { Order::Replay };
            return only(&[W::Restart, W::Again, W::Resume, W::Start, W::First, W::Tale, W::It, W::Slide]).then_some(order);
        }
        // « On » accompagne « reprend » : seul, il ne dit rien.
        if has(W::Resume) {
            return (only(&[W::Resume, W::Tale]) && !(said == [W::Resume] && number.is_some())).then_some(Order::Resume);
        }
        if has(W::All) {
            return (has(W::Close) && only(&[W::Close, W::All, W::Window, W::Stack, W::It])).then_some(Order::CloseAll);
        }
        if any(&[W::Close, W::Stop]) && has(W::Tale) {
            return only(&[W::Close, W::Stop, W::Tale]).then_some(Order::StopTale);
        }
        if has(W::Close) {
            let front = if has(W::Meeting) {
                Front::Meeting
            } else if has(W::Card) {
                Front::Card
            } else if has(W::Message) {
                Front::Message
            } else if has(W::Window) {
                Front::View
            } else {
                Front::Any
            };
            return only(&[W::Close, W::It, W::Window, W::Card, W::Message, W::Meeting, W::Announce]).then_some(Order::Close(front));
        }
        if has(W::Stop) {
            return only(&[W::Stop, W::It]).then_some(Order::Stop);
        }
        if has(W::Stack) {
            return only(&[W::Show, W::Open, W::Stack]).then_some(Order::ShowStack);
        }
        if any(&[W::Show, W::Open]) && has(W::Meeting) {
            return only(&[W::Show, W::Open, W::Meeting]).then_some(Order::ShowMeeting);
        }
        if any(&[W::Show, W::Open]) && (has(W::Announce) || only(&[W::Show, W::Open, W::It])) {
            return only(&[W::Show, W::Open, W::It, W::Announce, W::Last]).then_some(Order::Open);
        }
        if has(W::Start) {
            return only(&[W::Start, W::It, W::Tale]).then_some(Order::Start);
        }
    }
    // « Relance la 1 », « recommence la diapo 3 depuis le début » : cette diapo, depuis son premier mot.
    let again = any(&[W::Restart, W::Again, W::Start]);
    if let Some(number) = number {
        let allowed = only(&[W::Go, W::Show, W::Back, W::Slide, W::Card, W::It, W::Start, W::Restart, W::Again, W::First]);
        let placed = !again && any(&[W::First, W::Back]);
        let pointed = has(W::Slide) || article || any(&[W::Go, W::Show]) || again;
        return (allowed && !placed && pointed && number > 0).then_some(Order::Page(number));
    }
    // Les places : « la suivante », « reviens au début ».
    if !only(&[W::Go, W::Advance, W::Back, W::Show, W::Next, W::Previous, W::First, W::Last, W::Slide, W::Card, W::It]) {
        return None;
    }
    let places = [has(W::Next), has(W::Previous), has(W::First), has(W::Last)];
    match places {
        [true, false, false, false] if !has(W::Back) => Some(Order::Next),
        [false, true, false, false] => Some(Order::Previous),
        [false, false, true, false] => Some(Order::First),
        [false, false, false, true] => Some(Order::Last),
        [false, false, false, false] if has(W::Back) => Some(Order::Previous),
        [false, false, false, false] if has(W::Advance) => Some(Order::Next),
        _ => None,
    }
}

#[cfg(test)]
thread_local! {
    /// La mesure « avant » : les mêmes phrases, sans les ordres.
    static OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Ce qui vient d’être fermé.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Closed {
    Content(String),
    Meeting(String),
}

impl Pill {
    /// Les règles existantes lisent déjà ces mots : accord, choix, bouton, « suivant », nom d’une voix.
    pub(super) fn read_by_rules(&self, text: &str) -> bool {
        let approving = self.in_words_reach().is_some_and(|question| question.approval.is_some()) && (consent::allows(text) || consent::denies(text));
        approving
            || self.screen().is_some_and(|screen| gestures::ruled(text, &screen) != gestures::Act::Words || contents::asked_on(text, &screen).is_some())
    }

    /// L’ordre de vidéo que disent ces mots devant une vidéo, un son, ou une page qui en lie une (AP-179).
    fn media_read(&self, text: &str) -> Option<Order> {
        let order = media_words::read(text)?;
        match order {
            _ if self.media_front().is_some() => Some(order),
            // « Lance la vidéo » sur une page : les mots la nomment.
            Order::Play if media_words::names_video(text) && self.page_front() => Some(Order::LinkedVideo),
            _ => None,
        }
    }

    /// Une page web ou un texte mis en forme devant : il peut lier une vidéo.
    fn page_front(&self) -> bool {
        let show = self.preview.as_ref().and_then(|(question, item)| self.question(question).ok()?.item(item)?.1.show.as_ref());
        show.is_some_and(|show| match &show.file {
            Some(file) => matches!(file.kind, Some(Kind::Html | Kind::Markdown)),
            None => show.image.is_none() && show.body.contains("]("),
        })
    }

    /// Cet ordre fait-il quelque chose maintenant ? `speaking` : Alfred parle.
    pub(super) fn applies(&self, order: &Order, speaking: bool) -> bool {
        let preview = self.preview.is_some();
        let several = self.screen().is_some_and(|screen| screen.front.is_some() && (screen.pages > 1 || screen.question.contents().count() > 1))
            || self.tale_steps() > 1;
        let stack = self.stack_seen();
        let meeting = self.meeting.is_some();
        let message = matches!(self.phase, Phase::Reply { .. } | Phase::Report { .. } | Phase::Failed { .. });
        let tale = self.tale_done();
        let recording = self.recording_meeting().is_some();
        let waiting = !preview && self.latest_content().is_some();
        let media = self.media_front().is_some();
        match order {
            Order::Play | Order::Rewatch | Order::SeekTo(_) | Order::Skip(_) | Order::SeekEnd => media && !self.media_failed(),
            Order::BackToShow => self.detour.is_some() || self.tale_film(),
            Order::LinkedVideo => self.page_front(),
            Order::Notice(_) => true,
            Order::Pause | Order::Resume if media => !self.media_failed(),
            Order::Next | Order::Previous => several || !preview && stack && self.cards().len() > 1,
            Order::First | Order::Last | Order::Page(_) => several,
            Order::Show(name) => self.named_item(name).is_some() || self.named_content(name).is_some(),
            Order::Pause => tale == Some(false),
            Order::Resume => tale.is_some(),
            Order::Restart => tale.is_some() || several || !preview && self.told_content().is_some(),
            Order::Replay => tale.is_some() || self.last_said.is_some(),
            Order::Start => tale.is_some() || waiting || media,
            // Pendant un récit, « stop » le met en pause ; hors récit, il coupe la voix.
            Order::Stop => tale == Some(false) || speaking || self.media_playing(),
            Order::StopTale => preview,
            Order::Open => waiting,
            Order::Reopen => match &self.closed {
                Some(Closed::Content(id)) => self.preview.as_ref().is_none_or(|(shown, _)| shown != id) && self.kept_content(id).is_some(),
                Some(Closed::Meeting(_)) => !meeting,
                None => false,
            },
            Order::Close(front) => match front {
                Front::Any => preview || meeting || stack || message,
                Front::View => preview || meeting || stack,
                Front::Card => stack,
                Front::Message => message,
                Front::Meeting => meeting,
            },
            Order::CloseAll => preview || meeting || stack || message || !self.holds_nothing(),
            Order::ListenStop => recording || self.live_since.is_some(),
            Order::ShowMeeting => recording,
            Order::StopConversation => self.live_since.is_some(),
            Order::StartConversation => self.live_since.is_none(),
            Order::Retell(voice) => {
                let known = if voice.is_empty() { !self.voices.is_empty() } else { voice == library::USUAL || library::named(&self.voices, voice).is_some() };
                known && self.told_content().is_some()
            }
            Order::Undo => self.undo.is_some(),
            Order::ShowStack | Order::Hush | Order::ListenStart | Order::OpenApp { .. } => true,
            Order::Desk(_) | Order::Running | Order::StopWork | Order::Settings => true,
        }
    }

    /// Fait cet ordre. La seule exécution : ce qui touche autre chose que la pastille repart en [`Effect::Order`].
    pub(super) fn apply(&mut self, order: &Order) -> Effect {
        match order {
            Order::Next => self.step_to(Browse::Next),
            Order::Previous => self.step_to(Browse::Previous),
            Order::First => self.step_to(Browse::First),
            Order::Last => self.step_to(Browse::Last),
            Order::Page(page) => self.step_to(Browse::Page(*page)),
            Order::Replay => {
                // Hors récit, « répète » redit la dernière phrase dite.
                let told = self.tale_done().is_some();
                self.tale_replay();
                self.done_order();
                if told { Effect::None } else { Effect::Order(Order::Replay) }
            }
            Order::Show(name) => {
                if let Some(item) = self.named_item(name) {
                    self.browse(&Browse::Item(item));
                } else if let Some(question) = self.named_content(name) {
                    self.open_content(question);
                }
                self.done_order()
            }
            // Devant une vidéo, la pause est la sienne : le récit attend sa fin.
            Order::Pause if self.media_front().is_some() => {
                self.media_pause();
                self.done_order()
            }
            Order::Pause => {
                self.tale_pause();
                self.done_order()
            }
            Order::Resume => {
                if self.media_front().is_some() {
                    self.media_play();
                }
                self.tale_resume();
                self.done_order()
            }
            Order::Play => {
                self.media_play();
                self.done_order()
            }
            Order::Rewatch => {
                self.media_skip(-media_words::STEP);
                self.media_play();
                self.done_order()
            }
            Order::SeekTo(at) => {
                let note = self.media_seek(f64::from(*at));
                self.done_order();
                note.map_or(Effect::None, |note| Effect::Order(Order::Notice(note)))
            }
            Order::Skip(seconds) => {
                let note = self.media_skip(*seconds);
                self.done_order();
                note.map_or(Effect::None, |note| Effect::Order(Order::Notice(note)))
            }
            Order::SeekEnd => {
                self.media_seek_end();
                self.done_order()
            }
            Order::BackToShow => {
                if !self.leave_clip() {
                    self.media_pause();
                    self.tale_leave_film();
                }
                self.done_order()
            }
            Order::LinkedVideo => {
                self.done_order();
                Effect::Order(Order::LinkedVideo)
            }
            Order::Notice(said) => Effect::Order(Order::Notice(said.clone())),
            Order::Restart => {
                if !self.tale_restart() {
                    match self.told_content().filter(|_| self.preview.is_none()) {
                        Some(question) => self.open_content(question),
                        None => {
                            self.browse(&Browse::First);
                        }
                    }
                }
                self.done_order()
            }
            Order::Start => {
                if self.media_front().is_some() {
                    self.media_play();
                } else if self.tale_done().is_some() {
                    self.tale_resume();
                } else if let Some(question) = self.latest_content() {
                    self.open_content(question);
                }
                self.done_order()
            }
            Order::Stop if self.media_playing() => {
                self.media_pause();
                self.done_order()
            }
            Order::Stop => {
                // La voix d’un récit suit sa pause ; toute autre se coupe.
                let told = self.tale_done() == Some(false);
                self.tale_pause();
                self.done_order();
                if told { Effect::None } else { Effect::Order(Order::Hush) }
            }
            Order::StopTale => {
                self.close_preview();
                self.done_order();
                Effect::Order(Order::Hush)
            }
            Order::Open => {
                if let Some(question) = self.latest_content() {
                    self.open_content(question);
                }
                self.done_order()
            }
            Order::Reopen => {
                match self.closed.clone() {
                    Some(Closed::Content(id)) => {
                        if let Some(question) = self.kept_content(&id) {
                            self.open_content(question);
                        }
                    }
                    Some(Closed::Meeting(id)) => {
                        self.enlarge(&id, None);
                        self.done_order();
                        return Effect::Order(Order::ShowMeeting);
                    }
                    None => {}
                }
                self.done_order()
            }
            Order::Close(front) => {
                let front = *front;
                // Fermer la vidéo d’un lien rend sa diapo.
                if matches!(front, Front::Any | Front::View) && self.leave_clip() {
                    return self.done_order();
                }
                if front != Front::Meeting && front != Front::Card && front != Front::Message && self.preview.is_some() {
                    self.close_preview();
                } else if matches!(front, Front::Any | Front::View | Front::Meeting) && self.meeting.is_some() {
                    self.reduce(None);
                } else if front != Front::Message && self.stack_seen() {
                    let effect = self.close_front_card();
                    self.done_order();
                    return effect;
                } else {
                    self.close(Surface::Message);
                    return Effect::None;
                }
                self.done_order()
            }
            Order::CloseAll => {
                if self.preview.is_some() || self.meeting.is_some() {
                    self.close_preview();
                    self.reduce(None);
                    self.fold_stack();
                } else if !self.holds_nothing() {
                    self.done_order();
                    return self.close_all();
                }
                self.close(Surface::Message);
                self.done_order()
            }
            Order::ShowStack => {
                self.done_order();
                self.show_all();
                Effect::None
            }
            Order::Hush => {
                self.tale_pause();
                self.done_order();
                Effect::Order(Order::Hush)
            }
            Order::ShowMeeting => {
                if let Some(meeting) = self.recording_meeting() {
                    self.enlarge(&meeting, None);
                }
                self.done_order();
                Effect::Order(Order::ShowMeeting)
            }
            Order::ListenStart
            | Order::ListenStop
            | Order::StartConversation
            | Order::StopConversation
            | Order::Retell(_)
            | Order::Desk(_)
            | Order::Undo
            | Order::Running
            | Order::StopWork
            | Order::Settings => {
                self.done_order();
                Effect::Order(order.clone())
            }
            Order::OpenApp { conversation } => {
                self.done_order();
                if *conversation { Effect::Open { conversation: self.current_conversation() } } else { Effect::Reveal }
            }
        }
    }

    /// Le contenu raconté dont « relance » parle : celui qui est montré, sinon l’annonce qui attend, sinon le dernier
    /// fermé.
    fn told_content(&self) -> Option<Question> {
        if let Some((shown, _)) = &self.preview {
            return self.question(shown).ok().filter(|question| question.is_told()).cloned();
        }
        let closed = match &self.closed {
            Some(Closed::Content(id)) => self.kept_content(id),
            _ => None,
        };
        self.waiting_contents().into_iter().find(|question| question.is_told()).cloned().or_else(|| closed.filter(Question::is_told))
    }

    fn next_voice(&self) -> String {
        let current = self.telling().and_then(|telling| telling.voice);
        let at = current.and_then(|name| self.voices.iter().position(|voice| voice.name == name)).map_or(0, |at| at + 1);
        self.voices.get(at).map_or_else(|| library::USUAL.to_string(), |voice| voice.name.clone())
    }

    /// Redit le récit avec cette voix, sur place.
    fn retell(&mut self, wanted: &library::Wanted) {
        let Some(mut question) = self.told_content() else { return };
        question.told_by(wanted);
        for known in self.queue.iter_mut().filter(|known| known.id == question.id) {
            known.clone_from(&question);
        }
        for known in self.contents.iter_mut().filter(|known| known.question.id == question.id) {
            known.question.clone_from(&question);
        }
        if self.preview.as_ref().is_none_or(|(shown, _)| *shown != question.id) {
            self.open_content(question);
        }
        self.forget_tale();
        self.follow_tale();
        self.tale_restart();
    }

    /// Le geste est fait : la barre se repose. Une dictée, une saisie ou un accord en délai restent.
    fn done_order(&mut self) -> Effect {
        if !self.is_taken() && !matches!(self.phase, Phase::Confirmed { undo: Some(_), .. }) {
            self.phase = Phase::Closed;
        }
        Effect::None
    }

    /// Une autre diapo, une autre page, un autre contenu, ou la carte suivante de la pile.
    fn step_to(&mut self, to: Browse) -> Effect {
        // Devant un récit, aller à une diapo la redit depuis son premier mot, même déjà devant, en pause ou finie.
        match to {
            Browse::First if self.tale_jump(0) => return self.done_order(),
            Browse::Page(page) if self.tale_jump(page.saturating_sub(1)) => return self.done_order(),
            _ => {}
        }
        if self.tale_turn(&to) {
            return self.done_order();
        }
        match self.screen().filter(|screen| screen.front.is_some()) {
            Some(screen) => {
                // Sans pages à tourner, « la 4 » est le quatrième contenu.
                let to = match to {
                    Browse::Page(page) if self.pages().is_none() => {
                        let nth = screen.question.contents().nth(page.saturating_sub(1));
                        nth.map_or(to.clone(), |item| Browse::Item(item.id.clone()))
                    }
                    other => other,
                };
                self.act(&screen.question.id, gestures::Act::Browse(to), String::new())
            }
            None => {
                self.done_order();
                self.step_stack(to != Browse::Previous)
            }
        }
    }

    /// Les mots `text` sont-ils un ordre à faire maintenant ?
    pub(super) fn takes_order(&self, text: &str, speaking: bool) -> bool {
        if self.media_read(text).is_some_and(|order| self.applies(&order, speaking)) {
            return true;
        }
        let redits = |order: &Order| self.tale_done().is_some() && matches!(order, Order::First | Order::Page(_) | Order::Replay | Order::Restart);
        read(text, &self.voices).is_some_and(|read| (redits(&read.order) || !self.read_by_rules(text)) && self.applies(&read.order, speaking))
    }

    /// Fait l’ordre que disent ces mots. `None` : ils se lisent comme avant.
    pub(super) fn ordered(&mut self, text: &str, speaking: bool) -> Option<Effect> {
        #[cfg(test)]
        if OFF.with(std::cell::Cell::get) {
            return None;
        }
        // Devant une vidéo, ses ordres passent devant : « avance » et « recule » s’y comptent en secondes.
        if let Some(order) = self.media_read(text).filter(|order| self.applies(order, speaking)) {
            if matches!(self.phase, Phase::Listening | Phase::Typing { .. }) {
                self.phase = Phase::Closed;
            }
            self.decided = None;
            self.acted = true;
            return Some(self.apply(&order));
        }
        // Devant un récit, « reviens au début » et « la 1 » le redisent : avant les règles, qui ne tournent que la vue.
        let redits = self.tale_done().is_some()
            && read(text, &self.voices).is_some_and(|read| matches!(read.order, Order::First | Order::Page(_) | Order::Replay | Order::Restart));
        if self.read_by_rules(text) && !redits {
            return None;
        }
        // Ce que Laya a lu dans ces mêmes mots ([`decide`]).
        if let Some((_, order)) = self.decided.take().filter(|(said, order)| said == text && self.applies(order, speaking)) {
            if matches!(self.phase, Phase::Listening | Phase::Typing { .. }) {
                self.phase = Phase::Closed;
            }
            self.acted = true;
            return Some(self.apply(&order));
        }
        if let Some(read) = read(text, &self.voices) {
            return self.applies(&read.order, speaking).then(|| {
                // Ces mots sont la dictée ou la saisie en cours : elle est finie.
                if matches!(self.phase, Phase::Listening | Phase::Typing { .. }) {
                    self.phase = Phase::Closed;
                }
                self.acted = true;
                self.apply(&read.order)
            });
        }
        // « Tu peux me montrer celui de Claire » : le nom se relit sans les politesses.
        let screen = self.screen().filter(|screen| screen.front.is_some())?;
        match questions::interpret_browse(&bare(text), &screen.question, screen.pages) {
            Some(SpokenPreview::Browse(to @ Browse::Item(_))) => Some(self.act(&screen.question.id, gestures::Act::Browse(to), String::new())),
            _ => None,
        }
    }

    /// Ce qui est à l’écran, pour l’agent.
    pub(super) fn screen_state(&self, speaking: bool) -> Value {
        let preview = self.preview.as_ref().and_then(|(id, item)| {
            let question = self.question(id).ok()?;
            let front = question.item(item).map(|(_, item)| gestures::described(item).trim().to_string());
            let pages = self.pages().map(|pages| json!({ "at": pages.at, "count": pages.count }));
            Some(json!({ "content": id, "title": question.question, "item": front, "items": question.contents().count(), "page": pages }))
        });
        let waiting: Vec<Value> = self.waiting_contents().into_iter().map(|question| json!({ "content": question.id, "title": question.question, "from": question.agent })).collect();
        json!({
            "shown": preview,
            "meeting": self.meeting.as_ref().map(|big| big.id.clone()),
            "stack": self.stack_seen(),
            "tale": self.telling().map(|telling| telling.state),
            "speaking": speaking,
            "waiting": waiting,
            "listening": self.recording_meeting(),
            "conversation": self.live_since.is_some(),
            "video": self.media_state(),
        })
    }
}

/// L’ordre d’une action que Laya a lue. Le numéro et le nom de voix viennent des mots : absents, l’agent lit.
pub(crate) fn of_action(action: &str, said: &str, voices: &[LibraryVoice]) -> Option<Order> {
    let words = consent::plain(said);
    Some(match action {
        // Un nombre qui n’est pas une durée (« de deux jours ») ne vise pas la vidéo.
        id if id.starts_with("video_") && media_words::stray_number(said) => return None,
        "video_forward" => Order::Skip(media_words::duration_in(said).map_or(Some(media_words::STEP), |time| i32::try_from(time).ok())?),
        "video_back" => Order::Skip(-media_words::duration_in(said).map_or(Some(media_words::STEP), |time| i32::try_from(time).ok())?),
        "video_seek" => match media_words::duration_in(said) {
            Some(time) => Order::SeekTo(time),
            None if media_words::names_start(said) => Order::SeekTo(0),
            None if media_words::names_end(said) => Order::SeekEnd,
            None => return None,
        },
        "video_rewatch" => Order::Rewatch,
        "video_show" => Order::BackToShow,
        "open" => Order::Open,
        "start" => Order::Start,
        "pause" => Order::Pause,
        "resume" => Order::Resume,
        "replay" => Order::Replay,
        "restart" => Order::Restart,
        "play" => Order::Page(words.iter().find_map(|word| number(word)).filter(|page| *page > 0)?),
        "next" => Order::Next,
        "previous" => Order::Previous,
        "close" => Order::Close(Front::Any),
        "reopen" => Order::Reopen,
        // Une voix nommée, la sienne pour « Alfred », sinon la suivante (nom vide).
        "voice" => {
            let spans = (0..words.len()).flat_map(|from| (from + 1..=words.len().min(from + 4)).rev().map(move |to| (from, to)));
            let named = spans.map(|(from, to)| words[from..to].join(" ")).find(|name| library::named(voices, name).is_some());
            let usual = words.iter().any(|word| word == "alfred") && words.iter().any(|word| kind(word) == Some(Word::Voice));
            Order::Retell(named.or_else(|| usual.then(|| library::USUAL.to_string())).unwrap_or_default())
        }
        "live_start" => Order::StartConversation,
        "live_stop" => Order::StopConversation,
        "listen_start" => Order::ListenStart,
        "listen_stop" => Order::ListenStop,
        "stack" => Order::ShowStack,
        "close_all" => Order::CloseAll,
        "hush" => Order::Hush,
        "meeting_show" => Order::ShowMeeting,
        "open_app" => Order::OpenApp { conversation: false },
        "undo" => Order::Undo,
        "running" => Order::Running,
        "stop_work" => Order::StopWork,
        "settings" => Order::Settings,
        desk => Order::Desk(of_desk(desk, said)?),
    })
}

/// La musique est-elle nommée ? « Pause », « suivante » seuls visent l’écran.
pub(crate) fn names_music(said: &str) -> bool {
    const MUSIC: &str = "musique chanson chansons morceau morceaux piste titre playlist album zik spotify podcast radio disque lecture son music song songs track tracks playback musik lied titel wiedergabe musica cancion tema pista reproduccion canzone brano pezzo riproduzione";
    consent::plain(said).iter().any(|word| MUSIC.split(' ').any(|known| known == word))
}

/// La commande de l’ordinateur d’une action. La musique doit être nommée (« suivante » seul vise l’écran) ; une page,
/// une conversation ou une automatisation d’Alfred à ouvrir va à l’agent ; ce qui manque (durée, niveau) aussi.
fn of_desk(action: &str, said: &str) -> Option<Desk> {
    const ALFRED: &str = "page pages conversation conversations automatisation automatisations reglages parametres preferences settings seite pagina";
    let words = consent::plain(said);
    let holds = |list: &str| words.iter().any(|word| list.split(' ').any(|known| known == word));
    let name = match action {
        "music_pause" => "pause",
        "music_resume" => "resume",
        "music_next" => "next",
        "music_previous" => "previous",
        "app_open" => "open",
        other => other,
    };
    if !crate::desk::api::ACTIONS.contains(&name) || (action.starts_with("music_") && !names_music(said)) || (name == "open" && holds(ALFRED)) {
        return None;
    }
    Desk::from_words(name, said, None).ok()
}

impl Pill {
    /// La situation que Laya lit avec la phrase.
    fn situation(&self) -> String {
        let tale = match self.telling().map(|telling| telling.state) {
            Some("done") => Some("finie"),
            Some("paused") => Some("en pause"),
            Some(_) => Some("en cours"),
            None => (self.preview.is_none() && self.waiting_contents().iter().any(|question| question.is_told())).then_some("prête"),
        };
        let shown = self.preview.is_some() || self.meeting.is_some();
        let video = self.media_front().map(|_| self.media_playing());
        laya().action_situation(tale, shown, video, self.recording_meeting().is_some(), self.live_since.is_some())
    }
}

/// Après les règles : Laya dit-elle une action faisable ? Elle reste alors dans la pastille jusqu’au passage des mots
/// ([`Pill::ordered`]). Devant une question qui attend, seuls les gestes lisent (accords).
pub(super) async fn decide(state: &Arc<AppState>, text: &str) -> Option<Order> {
    // « Non, pas ça » : ce que Laya vient de faire ne se fait plus pour ces mots.
    const NOT_THAT: &str = "non pas ca|pas ca|c est pas ca|no not that|not that|nein nicht das|no eso no|no non quello";
    let said = bare(text);
    if NOT_THAT.split('|').any(|known| known == said) {
        let wrong = super::pill().acted_read.take();
        if let Some(wrong) = wrong {
            if let Err(error) = crate::blocking::run(|| state.port::<dyn crate::ai::api::Decisions>().learn(state, laya().action_id(&wrong), &wrong, ACTION_AGENT, Source::Correction)) {
                log::warn!("Action à la voix : correction non gardée ({})", error.message);
            }
        }
    }
    let read_text = {
        let mut pill = super::pill();
        pill.decided = None;
        pill.unseen = None;
        let awaits = pill.screen().is_some_and(|screen| screen.question.awaits());
        if awaits || !laya().action_is_short(text) || pill.takes_order(text, super::ties::speaking()) || pill.read_by_rules(text) {
            return None;
        }
        laya().action_text(text, &pill.situation())
    };
    let action = laya().read_action(state, &read_text).await;
    let mut pill = super::pill();
    let order = action.and_then(|action| of_action(action, text, &pill.voices)).filter(|order| pill.applies(order, super::ties::speaking()));
    match &order {
        Some(order) => {
            pill.decided = Some((text.to_string(), order.clone()));
            pill.acted_read = Some(read_text);
        }
        // L’agent la lit : s’il en fait un geste, ce sera un exemple.
        None => pill.unseen = Some(read_text),
    }
    order
}

/// La pastille apprend les noms des voix, pour lire « avec ma voix » sans attendre.
pub(super) fn learn_voices(state: &AppState) {
    if let Ok(voices) = crate::blocking::run(|| state.port::<dyn library::Voices>().library(state)) {
        super::pill().voices = voices;
    }
}

/// Fait un ordre venu d’ailleurs que des mots de la pastille (outil `screen`, fil d’Alfred).
pub(super) async fn make(state: &Arc<AppState>, order: &Order) {
    let effect = {
        let mut pill = super::pill();
        let phase = pill.phase.clone();
        let busy = pill.is_taken() || phase == Phase::Thinking;
        let effect = pill.apply(order);
        // La dictée, la saisie ou la réponse attendue continuent.
        if busy {
            pill.phase = phase;
        }
        effect
    };
    super::run(state, effect).await;
}

/// Ce qu’un ordre fait hors de la pastille.
pub(super) fn carry_out(state: &Arc<AppState>, order: Order) {
    match order {
        Order::Hush => super::background(async { super::ties::hush().await }),
        Order::StartConversation => live::start(state),
        Order::Retell(voice) => {
            // Sans nom : la voix de la bibliothèque qui suit celle du récit.
            let voice = if voice.is_empty() { super::pill().next_voice() } else { voice };
            let wanted = crate::blocking::run(|| state.port::<dyn library::Voices>().wanted(state, &voice));
            super::pill().retell(&wanted);
            super::publish(state, false);
        }
        Order::ListenStart => {
            let state = state.clone();
            super::background(async move {
                if let Err(error) = state.port::<dyn crate::entry::api::Commands>().command(&state, "meetings.record.start", json!({})).await {
                    hearing::failed(&state, tell::MEETING_TARGET, &crate::i18n::translate(&error.message));
                }
            });
        }
        Order::ListenStop | Order::StopConversation => {
            if !live::stop() {
                if let Err(error) = crate::blocking::run(|| state.port::<dyn crate::meetings::api::Recording>().stop(state)) {
                    log::info!("Écoute arrêtée : {}", error.message);
                }
            }
        }
        Order::ShowMeeting => {
            let meeting = super::pill().meeting.as_ref().map(|big| big.id.clone());
            if let Some(meeting) = meeting {
                super::voices::follow(state, &meeting);
            }
        }
        Order::Desk(order) => desk(state, order),
        Order::Undo => {
            let undo = super::pill().undo.take();
            if let Some(order) = undo {
                desk(state, order);
            }
        }
        Order::Replay => {
            let said = super::pill().last_said.clone();
            if let Some(said) = said {
                say(state, said);
            }
        }
        Order::Running => {
            let running = activities();
            let said = if running.is_empty() {
                crate::i18n::tr("Rien ne tourne.")
            } else {
                running.iter().map(|(_, label)| label.as_str()).collect::<Vec<_>>().join(", ")
            };
            told(state, &said, true);
        }
        Order::StopWork => stop_work(state),
        Order::Settings => command(state, "app.open", json!({ "settings": "premiers" })),
        Order::Notice(said) => tell::card(state, &said, false),
        Order::LinkedVideo => {
            let state = state.clone();
            super::background(async move { player::open_linked(&state, None).await });
        }
        _ => {}
    }
}

/// Une commande du cœur, comme la fenêtre la lance.
fn command(state: &Arc<AppState>, name: &'static str, args: Value) {
    let state = state.clone();
    super::background(async move {
        if let Err(error) = state.port::<dyn crate::entry::api::Commands>().command(&state, name, args).await {
            tell::card(&state, &crate::i18n::translate(&error.message), true);
        }
    });
}

/// La commande de l’ordinateur : sa réponse se montre, et se dit si c’était une question.
fn desk(state: &Arc<AppState>, order: Desk) {
    let order = match order {
        // « Rappelle-moi ça » : ce qui est devant lui.
        Desk::Alarm { kind, when, subject: None } => {
            let pill = super::pill();
            let front = pill.preview.as_ref().and_then(|(id, _)| pill.question(id).ok()).map(|question| question.question.clone());
            Desk::Alarm { kind, when, subject: front }
        }
        other => other,
    };
    let state = state.clone();
    super::background(async move {
        match state.port::<dyn crate::desk::api::Computer>().make(&state, order).await {
            Ok(done) => {
                if done.undo.is_some() {
                    super::pill().undo = done.undo.clone();
                }
                told(&state, &done.said, done.aloud);
            }
            Err(error) => tell::card(&state, &crate::i18n::translate(&error.message), true),
        }
    });
}

/// La réponse d’une commande : montrée près de l’heure, dite si `aloud`.
pub(crate) fn told(state: &Arc<AppState>, said: &str, aloud: bool) {
    tell::card(state, said, false);
    if aloud {
        say(state, said.to_string());
    }
}

/// Gardée pour « répète ».
pub(crate) fn said_aloud(phrase: &str) {
    super::pill().last_said = Some(phrase.to_string());
}

fn say(state: &Arc<AppState>, phrase: String) {
    let state = state.clone();
    super::background(async move {
        if let Err(error) = state.port::<dyn library::Speech>().say_in_turn(&state, &phrase, true, &library::Speaker::default()).await {
            log::warn!("Réponse non dite : {}", error.message);
        }
    });
}

/// Ce qui travaille : (identifiant, libellé).
fn activities() -> Vec<(String, String)> {
    let view = super::activities::view_value();
    let text = |value: &Value, key: &str| value[key].as_str().unwrap_or_default().to_string();
    view["activities"].as_array().map(|list| list.iter().map(|one| (text(one, "id"), text(one, "label"))).collect()).unwrap_or_default()
}

/// Un seul travail : il s’arrête. Plusieurs : leurs noms, il dit lequel.
fn stop_work(state: &Arc<AppState>) {
    let running = activities();
    match running.as_slice() {
        [] => told(state, &crate::i18n::tr("Rien ne tourne."), true),
        [(id, _)] => command(state, "pill.activities.stop", json!({ "id": id })),
        several => {
            let names = several.iter().map(|(_, label)| label.as_str()).collect::<Vec<_>>().join(", ");
            told(state, &format!("{} {names}", crate::i18n::tr("Plusieurs travaux, dites lequel arrêter :")), true);
        }
    }
}

const ACTIONS: &[&str] = &[
    "next", "previous", "first", "last", "page", "show", "pause", "resume", "replay", "restart", "stop_tale", "open", "reopen", "close", "close_all",
    "show_stack", "hush", "listen_start", "listen_stop", "show_meeting", "start_conversation", "stop_conversation", "open_app", "state",
    "video_play", "video_pause", "video_seek", "video_skip",
];

/// Outil `screen`.
pub fn tool() -> Value {
    json!({
        "name": "screen",
        "group": "pastille",
        "description": "Fait tout de suite un geste à l’écran que l’utilisateur demande, comme lui : diapo ou page (`next`, `previous`, `first`, `last`, `page`), contenu par nom (`show`), récit (`pause`, `resume` là où il s’est arrêté, `replay` la diapo, `restart` tout, `stop_tale`), annonce (`open`, `reopen`), fermer (`close`, `close_all`), pile (`show_stack`), voix (`hush`), écoute de réunion (`listen_start`, `listen_stop`, `show_meeting`), conversation vocale continue (`start_conversation`, `stop_conversation` : sur sa demande seulement), application (`open_app`), son ou vidéo affiché (`video_play`, `video_pause`, `video_seek` avec `at`, `video_skip` avec `by` ; la réponse donne `video` : position, durée, en lecture). `state` rend ce qui est affiché et ce qui attend. Appelle-le d’abord, sans enquête, puis au plus une phrase courte.",
        "inputSchema": { "type": "object", "required": ["action"], "additionalProperties": false, "properties": {
            "action": { "enum": ACTIONS, "description": "Le geste." },
            "at": { "type": "string", "description": "`video_seek` : l’instant, « 2:00 », des secondes, ou « end »." },
            "by": { "type": "integer", "description": "`video_skip` : secondes, négatives pour reculer." },
            "target": { "type": "string", "description": "`page` : le numéro. `show`, `open` : le nom ou l’identifiant du contenu. `restart` : le nom d’une voix de la bibliothèque, pour redire le récit avec elle." } } },
    })
}

/// L’agent fait un geste. La réponse dit ce qui est à l’écran ensuite.
pub async fn agent_tool(state: &Arc<AppState>, conversation: &str, args: &Value) -> AppResult<Value> {
    let action: String = crate::error::arg(args, "action")?;
    let target = match &args["target"] {
        Value::Number(number) => Some(number.to_string()),
        value => value.as_str().map(|target| target.trim().to_string()).filter(|target| !target.is_empty()),
    };
    let named = || target.clone().ok_or_else(|| AppError::new("`target` manque : le nom ou l’identifiant du contenu (`state` les donne)."));
    let order = match action.as_str() {
        "next" => Some(Order::Next),
        "previous" => Some(Order::Previous),
        "first" => Some(Order::First),
        "last" => Some(Order::Last),
        "page" => Some(Order::Page(
            target.as_deref().and_then(|target| target.parse().ok()).filter(|page| *page > 0).ok_or_else(|| AppError::new("`target` manque : le numéro de la page."))?,
        )),
        "show" => Some(Order::Show(named()?)),
        "open" => Some(target.clone().map_or(Order::Open, Order::Show)),
        "pause" => Some(Order::Pause),
        "resume" => Some(Order::Resume),
        "replay" => Some(Order::Replay),
        "restart" => Some(target.clone().map_or(Order::Restart, Order::Retell)),
        "stop_tale" => Some(Order::StopTale),
        "reopen" => Some(Order::Reopen),
        "close" => Some(Order::Close(Front::Any)),
        "close_all" => Some(Order::CloseAll),
        "show_stack" => Some(Order::ShowStack),
        "hush" => Some(Order::Hush),
        // Par le chemin de `meeting_start` : sa case « Accès au micro » et sa carte valent ici aussi.
        "listen_start" => return state.port::<dyn crate::entry::api::Commands>().tool(state, conversation, "meeting_start", &json!({})).await,
        "listen_stop" => Some(Order::ListenStop),
        "show_meeting" => Some(Order::ShowMeeting),
        "start_conversation" => Some(Order::StartConversation),
        "stop_conversation" => Some(Order::StopConversation),
        "open_app" => Some(Order::OpenApp { conversation: false }),
        "state" => None,
        "video_play" => Some(Order::Play),
        "video_pause" => Some(Order::Pause),
        "video_seek" => {
            let at = args["at"].as_u64().map(|at| at.to_string()).or_else(|| args["at"].as_str().map(str::to_string)).or_else(|| target.clone());
            let at = at.ok_or_else(|| AppError::new("`at` manque : l’instant, « 2:00 », des secondes, ou « end »."))?;
            Some(match at.trim() {
                "end" => Order::SeekEnd,
                at => Order::SeekTo(media_words::instant(at).ok_or_else(|| AppError::new("`at` n’est pas un instant : « 2:00 », des secondes, ou « end »."))?),
            })
        }
        "video_skip" => {
            let by = args["by"].as_i64().or_else(|| args["by"].as_str().and_then(|by| by.trim().parse().ok())).and_then(|by| i32::try_from(by).ok());
            Some(Order::Skip(by.ok_or_else(|| AppError::new("`by` manque : les secondes, négatives pour reculer."))?))
        }
        other => return Err(AppError::new(format!("Action inconnue : « {other} » ({}).", ACTIONS.join(", ")))),
    };
    // La demande qu’Alfred n’avait pas lue : son geste en devient un exemple.
    let missed = super::pill().unseen.take();
    let action = match action.as_str() {
        "page" => "play",
        "close_all" | "replay" | "restart" | "next" | "previous" | "pause" | "resume" | "open" | "reopen" | "hush" => action.as_str(),
        "close" | "stop_tale" => "close",
        "video_play" => "start",
        "video_pause" => "pause",
        "show_stack" => "stack",
        "listen_start" | "listen_stop" => action.as_str(),
        "start_conversation" => "live_start",
        "stop_conversation" => "live_stop",
        _ => "",
    };
    if let Some(text) = missed.filter(|_| !action.is_empty()) {
        if let Err(error) = crate::blocking::run(|| state.port::<dyn crate::ai::api::Decisions>().learn(state, laya().action_id(&text), &text, action, Source::Alfred)) {
            log::warn!("Action à la voix : exemple non gardé ({})", error.message);
        }
    }
    let speaking = super::ties::speaking();
    learn_voices(state);
    if let Some(order) = &order {
        // Fermer et couper la voix marchent toujours : sans rien devant, il n’y a rien à faire.
        let always = matches!(order, Order::Close(_) | Order::CloseAll | Order::Hush);
        // Nommé par l’agent, un contenu gardé en base se relit.
        if let Order::Show(id) = order {
            if id.starts_with(contents::PREFIX) && contents::open(state, id)? {
                super::run(state, Effect::None).await;
                return Ok(super::pill().screen_state(speaking));
            }
        }
        let applies = match order {
            // Une vidéo en pause se « met en pause » sans erreur ; sans vidéo, c’est un fait à dire.
            Order::Pause if action.starts_with("video_") => super::pill().media_front().is_some(),
            _ => super::pill().applies(order, speaking),
        };
        if applies || *order == Order::Hush {
            make(state, order).await;
        } else if !always {
            return Err(AppError::new(missing(order)));
        }
    }
    Ok(super::pill().screen_state(super::ties::speaking()))
}

/// Le fait technique qui empêche, et quoi faire à la place.
fn missing(order: &Order) -> &'static str {
    match order {
        Order::Next | Order::Previous | Order::First | Order::Last | Order::Page(_) => {
            "Rien à tourner à l’écran : ni plusieurs contenus, ni pages. `state` dit ce qui est affiché ; `open` ouvre la dernière annonce."
        }
        Order::Show(_) => "Aucun contenu de ce nom à l’écran ni en attente : `state` donne leurs noms ; `ask_user` avec `show` en montre un nouveau.",
        Order::Pause | Order::Resume | Order::Replay | Order::Restart => "Aucun récit à l’écran : `state` dit ce qui est affiché.",
        Order::Stop | Order::StopTale => "Rien n’est affiché en grand : `hush` coupe la voix.",
        Order::Open | Order::Start => "Aucune annonce n’attend : `state` le confirme ; `ask_user` avec `show` en montre un nouveau.",
        Order::Play | Order::Rewatch | Order::SeekTo(_) | Order::Skip(_) | Order::SeekEnd => "Aucun son ni vidéo lisible à l’écran : `ask_user` avec `show` en montre un.",
        Order::Reopen => "Rien n’a été fermé depuis le démarrage d’Alfred : `show_stack` montre ce qui attend.",
        Order::ListenStop => "Aucune écoute en cours.",
        Order::ShowMeeting => "Aucune réunion en cours d’enregistrement : `meeting_show` montre une réunion gardée.",
        Order::StopConversation => "Aucune conversation continue en cours.",
        Order::StartConversation => "La conversation continue tourne déjà.",
        Order::Retell(_) => "Aucun récit à redire, ou aucune voix de ce nom dans la bibliothèque : `state` dit ce qui attend.",
        _ => "Rien à faire à l’écran.",
    }
}

#[cfg(test)]
#[path = "orders_tests.rs"]
mod tests;
