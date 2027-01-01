//! Les ordres d’un son ou d’une vidéo devant lui (AP-179) : « pause », « avance un peu », « va à deux minutes ».
//!
//! Lus **seulement** quand une vidéo ou un son est devant (`player.rs`) : sans lui, « avance », « recule » et « pause »
//! gardent leur sens d’ailleurs. Vocabulaire fermé, comme `orders.rs` : chaque mot doit être expliqué. « Suivante » et
//! « précédente » n’en sont pas : elles changent de contenu. « La deux » n’est pas un instant : un instant a une unité.

use super::consent;
use super::order::{Order};
use super::orders::{COURTESIES};

/// Le saut de « avance » et « recule » sans durée.
pub(super) const STEP: i32 = 10;
/// Mots au plus, politesses ôtées.
const MAX_WORDS: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum W {
    /// Va, mets-toi, place-toi.
    Go,
    Forward,
    Back,
    Play,
    Pause,
    Stop,
    Resume,
    Restart,
    Again,
    /// Ouvre, montre : seulement avec « la vidéo ».
    Open,
    Hour,
    Minute,
    Second,
    Half,
    Bit,
    Begin,
    End,
    /// « Ce passage ».
    Passage,
    /// La vidéo, le son.
    Media,
    /// La présentation, les diapos.
    Show,
    /// « à », « jusqu’à », « to » : un instant.
    To,
    /// « de », « by », « um » : une durée.
    By,
    Glue,
}

const WORDS: &[(W, &str)] = &[
    (W::Go, "va vas aller allez go jump mets mettre met mettez toi place positionne cale passe passer gehe geh spring springe ve vete vai salta salto ponlo ponte pon metti mettiti mach"),
    (W::Forward, "avance avancer avancez avant forward forwards ahead skip vor vorwarts vorspulen vorspringen spul spule adelante adelanta adelantar avanza avanzar avanti"),
    (W::Back, "recule reculer reculez reviens revenir revenez retour retourne retourner arriere rewind back backwards zuruck zuruckspulen zuruckspringen atras retrocede retroceder regresa vuelve volver torna tornare indietro"),
    (W::Play, "lis lire lecture joue jouer lance lancer lancez demarre demarrer play start starte spiel spiele abspielen reproduce reproducir riproduci avvia dale"),
    (W::Pause, "pause pauses pausa pose pausiere pausieren"),
    (W::Stop, "stop stopp arrete arreter arretez halte halt stoppe para deten ferma fermati"),
    (W::Resume, "reprends reprendre reprenez reprend continue continuer continuez poursuis resume weiter weitermachen fortsetzen continua sigue reanuda riprendi prosegui"),
    (W::Restart, "recommence recommencer restart depuis neustart reinicia ricomincia"),
    (W::Again, "remets remettre repasse repasser rejoue rejouer redonne encore again replay repeat nochmal noch repite repetir rimetti ripeti ancora wiederhole wiederholen"),
    (W::Open, "ouvre ouvrir open offne abre apri montre affiche show zeig muestra mostra"),
    (W::Hour, "heure heures h hour hours stunde stunden hora horas ora ore"),
    (W::Minute, "minute minutes min mins mn minuten minuto minutos minuti"),
    (W::Second, "seconde secondes sec secs s second seconds sekunde sekunden sek segundo segundos seg secondi secondo"),
    (W::Half, "demie demi half halbe halben media medio mezza mezzo"),
    (W::Bit, "peu bit little etwas bisschen poco poquito pochino po"),
    (W::Begin, "debut beginning anfang anfangs principio comienzo inizio"),
    (W::End, "fin end ende final finale fine"),
    (W::Passage, "passage moment moments part partie stelle momento parte passaggio pezzo trozo"),
    (W::Media, "video videos son audio film clip morceau sound ton tonspur sonido suono filmato"),
    (W::Show, "presentation diapo diapos diapositive diapositives slide slides slideshow folie folien prasentation presentacion diapositiva presentazione"),
    (W::To, "au aux jusqu jusque to until bis auf zum zur zu hasta fino al alla allo all"),
    (W::By, "de d di by um"),
    // Liaisons. « a » est lu à part : préposition devant un nombre, article devant une unité.
    (W::Glue, "a le la les l ce cet cette ces un une the this that it me moi te en du des der die das den dem im am zu el lo los las il i the me ça ca cela sa toi por en y und et and e plus more ein eine sur ans quel questo ese esa esta"),
];

/// Nombres écrits, cinq langues, jusqu’à 90. « Une » et « un » sont lus comme 1 devant une unité.
fn number(word: &str) -> Option<u32> {
    if let Ok(value) = word.parse::<u32>() {
        return (value <= 100_000).then_some(value);
    }
    const UNITS: &[(u32, &str)] = &[
        (1, "un une one ein eine einer einem einen uno una"),
        (2, "deux two zwei dos due"),
        (3, "trois three drei tres tre"),
        (4, "quatre four vier cuatro quattro"),
        (5, "cinq five funf cinco cinque"),
        (6, "six sechs seis sei"),
        (7, "sept seven sieben siete sette"),
        (8, "huit eight acht ocho otto"),
        (9, "neuf nine neun nueve nove"),
        (10, "dix ten zehn diez dieci"),
        (11, "onze eleven elf once undici"),
        (12, "douze twelve zwolf doce dodici"),
        (13, "treize thirteen dreizehn trece tredici"),
        (14, "quatorze fourteen vierzehn catorce quattordici"),
        (15, "quinze fifteen funfzehn quince quindici"),
        (16, "seize sixteen sechzehn dieciseis sedici"),
        (17, "seventeen siebzehn diecisiete diciassette"),
        (18, "eighteen achtzehn dieciocho diciotto"),
        (19, "nineteen neunzehn diecinueve diciannove"),
        (20, "vingt twenty zwanzig veinte venti"),
        (30, "trente thirty dreissig dreißig treinta trenta"),
        (40, "quarante forty vierzig cuarenta quaranta"),
        (45, "funfundvierzig"),
        (50, "cinquante fifty funfzig cincuenta cinquanta"),
        (60, "soixante sixty sechzig sesenta sessanta"),
        (70, "seventy siebzig setenta settanta"),
        (80, "eighty achtzig ochenta ottanta"),
        (90, "ninety neunzig noventa novanta"),
    ];
    UNITS.iter().find(|(_, words)| words.split(' ').any(|known| known == word)).map(|(value, _)| *value)
}

fn kind(word: &str) -> Option<W> {
    WORDS.iter().find(|(_, words)| words.split(' ').any(|known| known == word)).map(|(kind, _)| *kind)
}

/// « 2:30 » et « 1:02:03 » deviennent « 2 min 30 » et « 1 h 2 min 3 » ; « 2h30 » devient « 2 h 30 ».
fn spelled(text: &str) -> String {
    let split_h = |token: &str| -> Option<String> {
        let lower = token.to_lowercase();
        let (head, tail) = lower.split_once(['h'])?;
        let digits = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());
        (digits(head) && (tail.is_empty() || digits(tail))).then(|| format!("{head} h {tail}"))
    };
    text.split_whitespace()
        .map(|token| {
            let bare = token.trim_end_matches(['.', ',', '!', ';']);
            let parts: Vec<&str> = bare.split(':').collect();
            let numeric = parts.iter().all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()));
            match (numeric, parts.as_slice()) {
                (true, [minutes, seconds]) => format!("{minutes} min {seconds}"),
                (true, [hours, minutes, seconds]) => format!("{hours} h {minutes} min {seconds}"),
                _ => split_h(bare).unwrap_or_else(|| token.to_string()),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Les mots sans politesses.
fn words(text: &str) -> Vec<String> {
    let words = consent::plain(&spelled(text));
    let mut out = Vec::new();
    let mut at = 0;
    while at < words.len() {
        let polite = COURTESIES.iter().find_map(|phrase| {
            let length = phrase.split(' ').count();
            (words.len() >= at + length && phrase.split(' ').zip(&words[at..]).all(|(expected, word)| expected == word)).then_some(length)
        });
        // « Vas-y » est une politesse ; « va » seul commande.
        match polite {
            Some(length) => at += length,
            None => {
                out.push(words[at].clone());
                at += 1;
            }
        }
    }
    out
}

enum Token {
    Word(W),
    /// Une durée ou un instant, en secondes.
    Time(u32),
    Number,
}

/// Les mots en jetons : un nombre et son unité ne font qu’un instant. « Deux minutes trente », « une heure dix »,
/// « une minute et demie ».
fn tokens(words: &[String]) -> Option<Vec<Token>> {
    let mut out = Vec::new();
    let mut at = 0;
    let unit = |at: usize| words.get(at).and_then(|word| match kind(word) {
        Some(W::Hour) => Some(3600),
        Some(W::Minute) => Some(60),
        Some(W::Second) => Some(1),
        _ => None,
    });
    // Un nombre et les mots qu’il prend : « a minute », et « quarante cinq » qui n’en fait qu’un.
    let one = |at: usize| {
        let value = number(&words[at]).or_else(|| (matches!(words[at].as_str(), "a" | "an") && unit(at + 1).is_some()).then_some(1))?;
        Some(match words.get(at + 1).and_then(|word| number(word)).filter(|units| value >= 20 && value % 10 == 0 && *units < 10) {
            Some(units) => (value + units, 2),
            None => (value, 1),
        })
    };
    while at < words.len() {
        // « Une demi-minute », « half a minute ».
        if kind(&words[at]) == Some(W::Half) {
            let skip = usize::from(words.get(at + 1).is_some_and(|word| word == "a" || word == "an"));
            if let Some(size) = unit(at + 1 + skip) {
                out.push(Token::Time(size / 2));
                at += 2 + skip;
                continue;
            }
        }
        if let Some((first, width)) = one(at).filter(|(_, width)| unit(at + width).is_some()) {
            let mut total = 0u32;
            let (mut value, mut size) = (first, unit(at + width)?);
            let mut next = at + width + 1;
            loop {
                total = total.saturating_add(value.saturating_mul(size));
                // « et », « und », « and », « e », « y ».
                let joined = usize::from(words.get(next).is_some_and(|word| matches!(word.as_str(), "et" | "und" | "and" | "y" | "e")));
                let here = next + joined;
                if words.get(here).is_some_and(|word| kind(word) == Some(W::Half)) || words.get(here).is_some_and(|word| word == "a") && words.get(here + 1).is_some_and(|word| kind(word) == Some(W::Half)) {
                    let width = if words[here] == "a" { 2 } else { 1 };
                    total = total.saturating_add(size / 2);
                    next = here + width;
                    break;
                }
                let Some((more, width)) = (here < words.len()).then(|| one(here)).flatten() else { break };
                match unit(here + width) {
                    Some(smaller) if smaller < size => (value, size, next) = (more, smaller, here + width + 1),
                    // « Deux minutes trente » : le reste est l’unité d’en dessous.
                    None if size > 1 => {
                        total = total.saturating_add(more.saturating_mul(size / 60));
                        next = here + width;
                        break;
                    }
                    _ => break,
                }
            }
            out.push(Token::Time(total));
            at = next;
            continue;
        }
        match kind(&words[at]) {
            Some(W::Hour | W::Minute | W::Second) => return None,
            Some(word) => out.push(Token::Word(word)),
            None if words[at] == "a" => out.push(Token::Word(W::Glue)),
            None => {
                number(&words[at])?;
                out.push(Token::Number);
            }
        }
        at += 1;
    }
    Some(out)
}

/// Un instant écrit : « 90 », « 1:30 », « 1:02:08 », « 2m30s », « 1h10 ».
pub(super) fn instant(text: &str) -> Option<u32> {
    let text = text.trim();
    if let Ok(seconds) = text.trim_end_matches('s').parse() {
        return Some(seconds);
    }
    // « 2m30s » se lit comme « 2 m 30 s ».
    let mut spaced = String::new();
    for c in text.chars() {
        if spaced.chars().last().is_some_and(|last| last.is_ascii_digit() && c.is_alphabetic() || last.is_alphabetic() && c.is_ascii_digit()) {
            spaced.push(' ');
        }
        spaced.push(c);
    }
    // « 1h10 » s’écrit d’un bloc : `spelled` le coupe.
    let written = if text.contains(':') || text.contains('h') && !text.contains(' ') && !text.contains('m') { text.to_string() } else { spaced.replace(" m ", " min ") };
    let words = consent::plain(&spelled(&written));
    match tokens(&words)?.as_slice() {
        [Token::Time(seconds)] => Some(*seconds),
        _ => None,
    }
}

/// La durée ou l’instant dit dans ces mots, quels que soient les autres mots (l’ordre que Laya a lu).
pub(super) fn duration_in(text: &str) -> Option<u32> {
    let words = words(text);
    (0..words.len()).find_map(|from| {
        // Le plus long morceau qui ne fait qu’un instant.
        (from + 1..=words.len()).rev().find_map(|to| match tokens(&words[from..to])?.as_slice() {
            [Token::Time(seconds)] => Some(*seconds),
            _ => None,
        })
    })
}

/// Un nombre dit sans être un instant ni une durée : « de deux jours », « la 3 ».
pub(super) fn stray_number(text: &str) -> bool {
    duration_in(text).is_none() && words(text).iter().any(|word| !matches!(word.as_str(), "un" | "une" | "one" | "ein" | "eine" | "uno" | "una") && number(word).is_some())
}

fn names(text: &str, wanted: W) -> bool {
    words(text).iter().any(|word| kind(word) == Some(wanted))
}

pub(super) fn names_video(text: &str) -> bool {
    names(text, W::Media)
}

pub(super) fn names_start(text: &str) -> bool {
    names(text, W::Begin)
}

pub(super) fn names_end(text: &str) -> bool {
    names(text, W::End)
}

/// L’ordre que ces mots donnent devant un son ou une vidéo. `None` : ils se lisent comme ailleurs.
pub(crate) fn read(text: &str) -> Option<Order> {
    if text.contains(['?', '？', '¿']) || text.chars().count() > 100 {
        return None;
    }
    // « Résume » n’est pas « resume » : avec son accent, ou devant un article d’une autre langue, il demande un résumé.
    let lower = text.to_lowercase();
    if lower.contains("résum") || ["resume el ", "resume le ", "resume la "].iter().any(|asked| lower.starts_with(asked)) {
        return None;
    }
    let words = words(text);
    if words.is_empty() || words.len() > MAX_WORDS {
        return None;
    }
    // « à » devient « a » sans accent : devant un nombre, il désigne un instant.
    let points = words.iter().enumerate().any(|(at, word)| word == "a" && words.get(at + 1).is_some_and(|next| number(next).is_some()));
    let said = tokens(&words)?;
    let has = |wanted: W| said.iter().any(|token| matches!(token, Token::Word(word) if *word == wanted));
    let only = |allowed: &[W]| said.iter().all(|token| match token {
        Token::Word(word) => *word == W::Glue || allowed.contains(word),
        Token::Time(_) => true,
        Token::Number => false,
    });
    let times: Vec<u32> = said.iter().filter_map(|token| match token { Token::Time(time) => Some(*time), _ => None }).collect();
    let (forward, back) = (has(W::Forward), has(W::Back));
    if let [time] = times.as_slice() {
        let moves = [W::Go, W::Forward, W::Back, W::Play, W::Resume, W::To, W::By, W::Media, W::Again];
        if !only(&moves) || !(forward || back || has(W::Go) || has(W::Play) || has(W::Resume)) || forward && back {
            return None;
        }
        // Une durée se dit « de » ou sans rien derrière « avance » et « recule » ; un instant, « à », « to », « jusqu’à ».
        let instant = has(W::To) || points || !(forward || back) && !has(W::By);
        let time = *time;
        let signed = i32::try_from(time).ok()?;
        return Some(match instant {
            true => Order::SeekTo(time),
            false if back => Order::Skip(-signed),
            false => Order::Skip(signed),
        });
    }
    if !times.is_empty() {
        return None;
    }
    // Revenir aux diapos.
    if has(W::Show) {
        let back_to_show = back || has(W::Resume) || has(W::Go);
        return (back_to_show && !forward && only(&[W::Back, W::Resume, W::Go, W::Show, W::To])).then_some(Order::BackToShow);
    }
    if has(W::Begin) {
        let allowed = [W::Back, W::Go, W::Begin, W::Restart, W::Play, W::Resume, W::To, W::By, W::Media, W::Again, W::Forward];
        return (only(&allowed) && !forward).then_some(Order::SeekTo(0));
    }
    if has(W::End) {
        return (only(&[W::Go, W::Forward, W::End, W::To, W::By, W::Media]) && (has(W::Go) || forward)).then_some(Order::SeekEnd);
    }
    if has(W::Passage) {
        let again = has(W::Again) || back || has(W::Restart);
        return (again && only(&[W::Again, W::Back, W::Restart, W::Play, W::Passage, W::Go, W::To, W::By])).then_some(Order::Rewatch);
    }
    if has(W::Restart) {
        return only(&[W::Restart, W::Play, W::Resume, W::Media, W::By]).then_some(Order::SeekTo(0));
    }
    // « Encore » seul ne dit pas quoi.
    if has(W::Again) {
        return (has(W::Play) || has(W::Media)).then_some(Order::Rewatch).filter(|_| only(&[W::Again, W::Play, W::Media]));
    }
    if forward || back {
        // « Reviens à la vidéo » ne recule pas.
        let allowed = [W::Forward, W::Back, W::Bit, W::Go, W::Media];
        return (only(&allowed) && !(forward && back) && !(back && has(W::Media))).then_some(Order::Skip(if back { -STEP } else { STEP }));
    }
    if has(W::Pause) {
        return only(&[W::Pause, W::Go, W::Media, W::To, W::By, W::Stop]).then_some(Order::Pause);
    }
    if has(W::Stop) {
        return only(&[W::Stop, W::Media]).then_some(Order::Pause);
    }
    if has(W::Resume) {
        return only(&[W::Resume, W::Play, W::Media]).then_some(Order::Resume);
    }
    if has(W::Play) {
        return only(&[W::Play, W::Media, W::Open]).then_some(Order::Play);
    }
    (has(W::Open) && has(W::Media) && only(&[W::Open, W::Media])).then_some(Order::Play)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_order_is_read_in_five_languages() {
        use Order::{BackToShow, Pause, Play, Resume, Rewatch, SeekEnd, SeekTo, Skip};
        for (said, order) in [
            ("lis", Play), ("Lance la vidéo", Play), ("play", Play), ("play the video", Play), ("spiel das Video", Play), ("reproduce el vídeo", Play), ("riproduci", Play), ("ouvre la vidéo", Play),
            ("pause", Pause), ("Mets sur pause", Pause), ("stop", Pause), ("pause the video", Pause), ("Pausa", Pause),
            ("reprends", Resume), ("continue", Resume), ("weiter", Resume), ("riprendi", Resume),
            ("avance un peu", Skip(10)), ("avance", Skip(10)), ("recule", Skip(-10)), ("recule un peu s'il te plaît", Skip(-10)), ("skip forward a bit", Skip(10)), ("go back", Skip(-10)),
            ("ein bisschen zurück", Skip(-10)), ("adelanta un poco", Skip(10)), ("vai avanti", Skip(10)), ("torna indietro un po'", Skip(-10)),
            ("recule de trente secondes", Skip(-30)), ("avance de deux minutes", Skip(120)), ("Avance d'une minute et demie", Skip(90)),
            ("go back 30 seconds", Skip(-30)), ("skip ahead a minute", Skip(60)), ("spring 20 Sekunden zurück", Skip(-20)), ("retrocede quince segundos", Skip(-15)), ("vai avanti di due minuti", Skip(120)),
            ("va à deux minutes", SeekTo(120)), ("mets-toi à 2 min 30", SeekTo(150)), ("à une heure dix, va", SeekTo(4200)), ("va à 2:30", SeekTo(150)), ("va à 1h10", SeekTo(4200)),
            ("reviens à deux minutes", SeekTo(120)), ("avance jusqu'à trois minutes", SeekTo(180)), ("go to two minutes", SeekTo(120)), ("go back to 1:05", SeekTo(65)),
            ("vai a due minuti e mezzo", SeekTo(150)), ("spring auf 3 Minuten", SeekTo(180)),
            ("mets-toi à quarante cinq secondes", SeekTo(45)), ("va à deux minutes trente", SeekTo(150)),
            ("reviens au début", SeekTo(0)), ("recommence la vidéo", SeekTo(0)), ("back to the beginning", SeekTo(0)), ("zurück zum Anfang", SeekTo(0)), ("vuelve al principio", SeekTo(0)), ("torna all'inizio", SeekTo(0)),
            ("va à la fin", SeekEnd), ("go to the end", SeekEnd), ("geh ans Ende", SeekEnd),
            ("remets ce passage", Rewatch), ("repasse ce moment", Rewatch), ("play that part again", Rewatch), ("rimetti quel passaggio", Rewatch),
            ("reviens à la présentation", BackToShow), ("reprends la présentation", BackToShow), ("back to the slides", BackToShow), ("zurück zur Präsentation", BackToShow),
        ] {
            assert_eq!(read(said), Some(order), "{said}");
        }
    }

    #[test]
    fn what_is_not_an_order_of_the_video_is_left_alone() {
        for (written, seconds) in [("90", 90), ("90s", 90), ("1:30", 90), ("1:02:08", 3728), ("2m30s", 150), ("1h10", 4200), ("2 min 30", 150)] {
            assert_eq!(instant(written), Some(seconds), "{written}");
        }
        assert_eq!(instant("bientôt"), None);
        for said in [
            "suivante", "la précédente", "va à la deux", "la 3", "avance la réunion d'une heure", "recule le rendez-vous", "plus fort", "moins fort", "mets 40",
            "avance la réunion de deux minutes", "lance la présentation", "pause café à deux minutes", "encore", "pause ?", "va voir Paul", "dans deux minutes rappelle moi",
            "lance Spotify", "reprends le dossier", "go back to Paul", "envoie", "ferme", "coupe le son",
        ] {
            assert_eq!(read(said), None, "{said}");
        }
    }
}
