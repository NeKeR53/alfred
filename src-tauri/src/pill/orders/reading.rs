//! La lecture d’un ordre : un vocabulaire fermé, sans modèle.

use super::super::asks;
use super::super::ranks;
use super::{Front, LibraryVoice, Order, Read, bare_words, consent, laya, library, Desk, media_words};
use crate::ai::api::names_music;

/// Mots au plus, politesses ôtées.
pub(super) const MAX_WORDS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Word {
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

pub(super) const WORDS: &[(Word, &str)] = &[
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
pub(super) const NEAR: &[(Word, &str)] = &[
    (Word::Next, "suivante prochaine"),
    (Word::Previous, "precedent precedente"),
    (Word::Tale, "presentation"),
    (Word::Slide, "diapositive diapositives"),
    (Word::Stack, "notifications"),
];

pub(super) fn number(word: &str) -> Option<usize> {
    const MORE: [&str; 11] = ["dix", "onze", "douze", "treize", "quatorze", "quinze", "seize", "vingt", "ten", "eleven", "twelve"];
    const VALUES: [usize; 11] = [10, 11, 12, 13, 14, 15, 16, 20, 10, 11, 12];
    ranks::rank_of(word, 10_000).or_else(|| MORE.iter().position(|known| *known == word).map(|at| VALUES[at]))
}

pub(super) fn kind(word: &str) -> Option<Word> {
    let exact = WORDS.iter().find(|(_, words)| words.split(' ').any(|known| known == word)).map(|(kind, _)| *kind);
    exact.or_else(|| {
        (word.chars().count() >= 7)
            .then(|| NEAR.iter().find(|(_, words)| words.split(' ').any(|known| consent::close(known, word))))
            .flatten()
            .map(|(kind, _)| *kind)
    })
}

/// Ce qui précède une voix : « avec ma voix », « mit meiner Stimme ».
pub(super) const WITH: &[&str] = &["avec", "with", "mit", "con"];

/// « Avec ma voix », « avec la voix de Claire » : la voix de la bibliothèque nommée, et les mots sans elle.
pub(super) fn voiced(text: &str, voices: &[LibraryVoice]) -> Option<(String, String)> {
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
pub(super) const LISTED: &[(&str, &str)] = &[
    ("undo", "annule|annule ca|defais ca|undo|undo that|ruckgangig|deshaz|annulla"),
    ("running", "qu est ce qui tourne|what s running|was lauft|que esta en marcha|cosa sta girando"),
    ("stop_work", "arrete ce travail|arrete la tache|stop this job|stopp diese arbeit|deten este trabajo|ferma questo lavoro"),
    ("settings", "ouvre les reglages|ouvre les parametres|open the settings|offne die einstellungen|abre los ajustes|apri le impostazioni"),
];

pub(super) fn shape(text: &str) -> String {
    bare_words(text).iter().map(|word| if word.chars().all(|c| c.is_ascii_digit()) { "#" } else { word }).collect::<Vec<_>>().join(" ")
}

pub(super) fn listed(text: &str) -> Option<Order> {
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

pub(super) fn said_twice(text: &str, voices: &[LibraryVoice]) -> Option<Read> {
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

pub(super) fn read_one(text: &str, voices: &[LibraryVoice]) -> Option<Read> {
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
    if let Some(app) = asks::asks_app(text) {
        return Some(Read { order: Order::OpenApp { conversation: app == asks::AppAsk::Conversation }, named: true });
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

pub(super) fn meant(said: &[Word], number: Option<usize>) -> Option<Order> {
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

/// La commande de l’ordinateur d’une action. La musique doit être nommée (« suivante » seul vise l’écran) ; une page,
/// une conversation ou une automatisation d’Alfred à ouvrir va à l’agent ; ce qui manque (durée, niveau) aussi.
pub(super) fn of_desk(action: &str, said: &str) -> Option<Desk> {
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
