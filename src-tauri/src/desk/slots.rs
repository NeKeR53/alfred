//! Durée, heure, niveau et nom d’application lus dans les mots d’un ordre, en français, anglais, allemand, espagnol et
//! italien. Des fonctions pures.

use std::collections::HashMap;
use std::sync::OnceLock;

use chrono::{DateTime, Days, Local, NaiveTime, TimeZone, Timelike};

/// Quand un minuteur ou un rappel sonne.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// Dans tant de secondes.
    In(u64),
    /// À cette heure. `tomorrow` : « demain » ; `half` : « à 3 heures » peut être 15 h.
    Clock { hour: u32, minute: u32, tomorrow: bool, half: bool },
    /// À cet instant, en millisecondes (un rappel remis).
    Stamp(i64),
}

impl When {
    /// L’instant, à partir de `now`. `None` : cette heure n’existe pas ce jour-là.
    pub fn at(self, now: DateTime<Local>) -> Option<i64> {
        match self {
            When::In(seconds) => Some(now.timestamp_millis().saturating_add(seconds.min(366 * 86_400) as i64 * 1000)),
            When::Stamp(at) => Some(at),
            When::Clock { hour, minute, tomorrow, half } => {
                let on = |days: u64, hour: u32| {
                    let day = now.date_naive().checked_add_days(Days::new(days))?;
                    Local.from_local_datetime(&day.and_time(NaiveTime::from_hms_opt(hour, minute, 0)?)).earliest()
                };
                if tomorrow {
                    return on(1, hour).map(|at| at.timestamp_millis());
                }
                let mut hours = vec![hour];
                // « 3 heures » dit à 10 h : 15 h, avant demain 3 h.
                if half && (1..12).contains(&hour) {
                    hours.push(hour + 12);
                }
                hours
                    .iter()
                    .filter_map(|hour| on(0, *hour))
                    .find(|at| at.hour() * 60 + at.minute() > now.hour() * 60 + now.minute())
                    .or_else(|| on(1, hour))
                    .map(|at| at.timestamp_millis())
            }
        }
    }

    /// Des mots que [`when`] relit.
    pub(crate) fn spelled(self) -> String {
        match self {
            When::In(seconds) => format!("{seconds} s"),
            When::Clock { hour, minute, tomorrow, .. } => format!("{}{hour}:{minute:02}", if tomorrow { "demain " } else { "" }),
            When::Stamp(at) => format!("@{at}"),
        }
    }
}

/// Sans majuscules ni accents, ponctuation en espaces.
pub(crate) fn plain(text: &str) -> String {
    let folded: String = text
        .to_lowercase()
        .chars()
        .flat_map(|letter| {
            let letter = match letter {
                'à' | 'â' | 'ä' | 'á' | 'ã' => 'a',
                'é' | 'è' | 'ê' | 'ë' => 'e',
                'î' | 'ï' | 'í' | 'ì' => 'i',
                'ô' | 'ö' | 'ó' | 'ò' => 'o',
                'ù' | 'û' | 'ü' | 'ú' => 'u',
                'ç' => 'c',
                'ñ' => 'n',
                other => other,
            };
            if letter == 'ß' { vec!['s', 's'] } else { vec![letter] }
        })
        .map(|letter| if letter.is_alphanumeric() || matches!(letter, '%' | ':' | '@') { letter } else { ' ' })
        .collect();
    folded.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Les nombres de 0 à 100 écrits en lettres dans les cinq langues, sans accents.
fn numbers() -> &'static HashMap<String, u32> {
    static NUMBERS: OnceLock<HashMap<String, u32>> = OnceLock::new();
    NUMBERS.get_or_init(|| {
        let mut all = HashMap::new();
        let mut add = |said: String, value: u32| {
            all.entry(said).or_insert(value);
        };
        let split = |list: &'static str| list.split(' ').collect::<Vec<_>>();

        let fr = split("zero un deux trois quatre cinq six sept huit neuf dix onze douze treize quatorze quinze seize");
        let french = |value: u32| -> Vec<String> {
            let low = |value: u32| if value <= 16 { fr[value as usize].to_string() } else { format!("dix {}", fr[value as usize - 10]) };
            if value < 20 {
                return vec![low(value)];
            }
            if value == 100 {
                return vec!["cent".into()];
            }
            let tens = ["vingt", "trente", "quarante", "cinquante", "soixante"];
            let (base, rest): (Vec<&str>, u32) = match value {
                20..=69 => (vec![tens[value as usize / 10 - 2]], value % 10),
                70..=79 => (vec!["soixante", "septante"], value - 60),
                80..=89 => (vec!["quatre vingt", "quatre vingts", "octante"], value - 80),
                _ => (vec!["quatre vingt", "nonante"], value - 80),
            };
            base.iter()
                .flat_map(|base| {
                    let rest = if matches!(*base, "septante" | "nonante") { value % 10 } else { rest };
                    match rest {
                        0 => vec![(*base).to_string()],
                        1 => ["un", "une", "et un", "et une"].iter().map(|one| format!("{base} {one}")).collect(),
                        11 => vec![format!("{base} {}", low(rest)), format!("{base} et {}", low(rest))],
                        _ => vec![format!("{base} {}", low(rest))],
                    }
                })
                .collect()
        };
        let en = split("zero one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen");
        let en_tens = split("twenty thirty forty fifty sixty seventy eighty ninety hundred");
        let de = split("null eins zwei drei vier funf sechs sieben acht neun zehn elf zwolf dreizehn vierzehn funfzehn sechzehn siebzehn achtzehn neunzehn");
        let de_tens = split("zwanzig dreissig vierzig funfzig sechzig siebzig achtzig neunzig hundert");
        let es = split("cero uno dos tres cuatro cinco seis siete ocho nueve diez once doce trece catorce quince dieciseis diecisiete dieciocho diecinueve veinte veintiuno veintidos veintitres veinticuatro veinticinco veintiseis veintisiete veintiocho veintinueve");
        let es_tens = split("treinta cuarenta cincuenta sesenta setenta ochenta noventa cien");
        let it = split("zero uno due tre quattro cinque sei sette otto nove dieci undici dodici tredici quattordici quindici sedici diciassette diciotto diciannove");
        let it_tens = split("venti trenta quaranta cinquanta sessanta settanta ottanta novanta cento");

        for value in 0..=100u32 {
            for said in french(value) {
                add(said, value);
            }
            let (ten, unit) = (value as usize / 10, value as usize % 10);
            if value < 20 {
                add(en[value as usize].into(), value);
                add(de[value as usize].into(), value);
                add(it[value as usize].into(), value);
            } else {
                add(if unit == 0 || value == 100 { en_tens[ten - 2].into() } else { format!("{} {}", en_tens[ten - 2], en[unit]) }, value);
                let de_unit = if unit == 1 { "ein" } else { de[unit] };
                add(if unit == 0 || value == 100 { de_tens[ten - 2].into() } else { format!("{de_unit}und{}", de_tens[ten - 2]) }, value);
                let mut base = it_tens[ten - 2].to_string();
                if unit == 1 || unit == 8 {
                    base.pop();
                }
                add(if unit == 0 || value == 100 { it_tens[ten - 2].into() } else { format!("{base}{}", it[unit]) }, value);
            }
            if value < 30 {
                add(es[value as usize].into(), value);
            } else {
                add(if unit == 0 || value == 100 { es_tens[ten - 3].into() } else { format!("{} y {}", es_tens[ten - 3], es[unit]) }, value);
            }
        }
        for (said, value) in [("une", 1), ("ein", 1), ("eine", 1), ("einer", 1), ("einem", 1), ("una", 1), ("uno", 1), ("an", 1), ("zweihundert", 200)] {
            add(said.into(), value);
        }
        all
    })
}

/// Les mots, les nombres écrits en lettres devenus des chiffres, « 1h30 » et « 40% » découpés.
fn words(text: &str) -> Vec<String> {
    let mut split = Vec::new();
    for word in plain(text).split(' ') {
        let mut current = String::new();
        let mut digits = None;
        for letter in word.chars() {
            // « 14:00 » reste entier.
            let is = letter.is_ascii_digit() || letter == ':';
            if letter == '%' || digits.is_some_and(|was| was != is) {
                split.push(std::mem::take(&mut current));
            }
            current.push(letter);
            digits = Some(is);
        }
        split.push(current);
    }
    split.retain(|word| !word.is_empty());
    let numbers = numbers();
    let mut found = Vec::new();
    let mut at = 0;
    while at < split.len() {
        let long = (1..=4.min(split.len() - at)).rev().find_map(|size| numbers.get(&split[at..at + size].join(" ")).map(|value| (size, *value)));
        // « an » et « once » sont des mots ailleurs : seulement devant une unité.
        match long {
            Some((size, value)) if !(size == 1 && matches!(split[at].as_str(), "an" | "once") && !split.get(at + 1).is_some_and(|next| unit(next).is_some() || next == "uhr")) => {
                found.push(value.to_string());
                at += size;
            }
            _ => {
                found.push(split[at].clone());
                at += 1;
            }
        }
    }
    found
}

/// Les secondes d’une unité.
fn unit(word: &str) -> Option<u64> {
    match word {
        "s" | "sec" | "secs" | "seconde" | "secondes" | "second" | "seconds" | "sekunde" | "sekunden" | "segundo" | "segundos" | "secondo" | "secondi" => Some(1),
        "m" | "mn" | "min" | "mins" | "minute" | "minutes" | "minuten" | "minuto" | "minutos" | "minuti" => Some(60),
        "h" | "hr" | "hrs" | "heure" | "heures" | "hour" | "hours" | "stunde" | "stunden" | "hora" | "horas" | "ora" | "ore" => Some(3600),
        _ => None,
    }
}

/// La durée dite, en secondes. Un nombre seul compte en minutes.
pub fn duration(text: &str) -> Option<u64> {
    let mut said = format!(" {} ", words(text).join(" "));
    for (phrase, seconds) in [
        ("3 quarts d heure", "45 min"), ("un quart d heure", "15 min"), ("1 quart d heure", "15 min"), ("quart d heure", "15 min"), ("demi heure", "30 min"), ("demie heure", "30 min"),
        ("quarter of 1 hour", "15 min"), ("half 1 hour", "30 min"), ("half hour", "30 min"), ("halbe stunde", "30 min"), ("halben stunde", "30 min"), ("viertelstunde", "15 min"),
        ("cuarto de hora", "15 min"), ("media hora", "30 min"), ("quarto d ora", "15 min"), ("mezz ora", "30 min"), ("mezzora", "30 min"),
    ] {
        // « une demi-heure » : l’article devenu « 1 » part avec la locution.
        for before in [" 1 ", " "] {
            said = said.replace(&format!("{before}{phrase} "), &format!(" {seconds} "));
        }
    }
    let all: Vec<&str> = said.split_whitespace().collect();
    let (mut total, mut last, mut bare) = (0u64, None, None);
    let mut at = 0;
    while at < all.len() {
        if let Ok(number) = all[at].parse::<u64>() {
            match all.get(at + 1).and_then(|next| unit(next)) {
                Some(seconds) => {
                    total = total.saturating_add(number.saturating_mul(seconds));
                    last = Some(seconds);
                    at += 2;
                    continue;
                }
                // « 1 h 30 » : des minutes.
                None if last == Some(3600) => total = total.saturating_add(number * 60),
                None if last == Some(60) => total = total.saturating_add(number),
                // « un minuteur » : l’article n’est pas une durée.
                None if number > 1 || all.len() == 1 => bare = bare.or(Some(number)),
                None => {}
            }
        } else if matches!(all[at], "demie" | "demi" | "half" | "halb" | "media" | "mezza" | "mezzo") {
            total = total.saturating_add(last.unwrap_or(0) / 2);
        }
        at += 1;
    }
    if total == 0 {
        total = bare.map_or(0, |minutes| minutes.saturating_mul(60));
    }
    (total > 0).then_some(total)
}

/// Le niveau dit, de 0 à 100.
pub fn level(text: &str) -> Option<u8> {
    let said = words(text);
    if let Some(number) = said.iter().find_map(|word| word.parse::<u32>().ok()) {
        return Some(number.min(100) as u8);
    }
    let has = |list: &[&str]| said.iter().any(|word| list.contains(&word.as_str()));
    if has(&["max", "maximum", "maximo", "massimo", "fond", "full", "voll", "maximal", "tope"]) {
        Some(100)
    } else if has(&["moitie", "half", "halfte", "halb", "mitad", "meta", "mezzo"]) {
        Some(50)
    } else if has(&["minimum", "minimo", "mini"]) {
        Some(5)
    } else {
        None
    }
}

/// « à 14 h », « at 3 pm », « um halb acht » excepté : l’heure dite.
fn clock(text: &str) -> Option<When> {
    let said = words(text);
    let line = format!(" {} ", said.join(" "));
    let has = |phrases: &[&str]| phrases.iter().any(|phrase| line.contains(&format!(" {phrase} ")));
    let tomorrow = has(&["demain", "tomorrow", "manana", "domani"]) || (has(&["morgen"]) && !has(&["am morgen", "heute morgen", "guten morgen"]));
    let afternoon = has(&["pm", "p m", "du soir", "ce soir", "de l apres midi", "cet apres midi", "in the evening", "in the afternoon", "tonight", "abends", "nachmittags", "heute abend", "de la tarde", "de la noche", "di sera", "del pomeriggio", "stasera"]);
    let morning = has(&["am", "a m", "du matin", "in the morning", "vormittags", "de la manana", "di mattina"]) && !has(&["am morgen"]);
    let named = |list: &[&str]| said.iter().any(|word| list.contains(&word.as_str()));
    let (mut hour, mut minute, mut exact) = (None, 0u32, false);
    if named(&["midi", "noon", "mittag", "mediodia", "mezzogiorno"]) && !line.contains(" apres midi ") {
        (hour, exact) = (Some(12), true);
    } else if named(&["minuit", "midnight", "mitternacht", "medianoche", "mezzanotte"]) {
        (hour, exact) = (Some(0), true);
    }
    let mut rest = 0;
    if hour.is_none() {
        for (at, word) in said.iter().enumerate() {
            let (first, second) = word.split_once(':').unwrap_or((word, ""));
            let Ok(number) = first.parse::<u32>() else { continue };
            let next = said.get(at + 1).map_or("", String::as_str);
            let before = at.checked_sub(1).map_or("", |before| said[before].as_str());
            let marked = matches!(next, "h" | "heure" | "heures" | "uhr" | "pm" | "am" | "o") || word.contains(':');
            let led = matches!(before, "a" | "at" | "um" | "alle" | "las" | "la" | "vers" | "pour");
            // « dans 2 heures » est une durée, pas une heure.
            let delayed = matches!(before, "dans" | "in" | "en" | "tra" | "fra");
            if number <= 24 && (marked || led) && !delayed {
                hour = Some(number % 24);
                minute = second.parse().unwrap_or(0);
                rest = at + 1;
                break;
            }
        }
        if second_minutes(&said, rest).is_some() && minute == 0 {
            minute = second_minutes(&said, rest).unwrap_or(0);
        }
    }
    let mut hour = hour?;
    let after = format!(" {} ", said[rest.min(said.len())..].join(" "));
    let tail = |phrases: &[&str]| phrases.iter().any(|phrase| after.contains(&format!(" {phrase} ")));
    if tail(&["et demie", "et demi", "thirty", "y media", "e mezza", "e mezzo"]) {
        minute = 30;
    } else if tail(&["et quart", "y cuarto", "e un quarto"]) {
        minute = 15;
    } else if tail(&["moins le quart", "moins quart", "menos cuarto", "meno un quarto"]) {
        (hour, minute) = ((hour + 23) % 24, 45);
    }
    if afternoon && hour < 12 {
        hour += 12;
    } else if morning && hour == 12 {
        hour = 0;
    }
    (minute < 60).then_some(When::Clock { hour, minute, tomorrow, half: !exact && !afternoon && !morning && !tomorrow })
}

/// Les minutes dites après l’heure : « 14 h 30 ».
fn second_minutes(said: &[String], from: usize) -> Option<u32> {
    if from == 0 {
        return None;
    }
    said.iter().skip(from).take(2).find_map(|word| word.parse::<u32>().ok()).filter(|minute| *minute < 60)
}

/// Une heure dite, ou une durée.
pub fn when(text: &str) -> Option<When> {
    if let Some(at) = text.trim().strip_prefix('@').and_then(|at| at.parse().ok()) {
        return Some(When::Stamp(at));
    }
    let said = words(text);
    // Une durée se dit avec son unité ; « à 14 h » n’en est pas une.
    let delayed = said.iter().any(|word| matches!(word.as_str(), "dans" | "in" | "en" | "tra" | "fra"));
    let timed = said.iter().any(|word| unit(word).is_some_and(|seconds| seconds < 3600));
    if delayed || (timed && !said.iter().any(|word| matches!(word.as_str(), "a" | "at" | "um" | "alle"))) {
        if let Some(seconds) = duration(text) {
            return Some(When::In(seconds));
        }
    }
    clock(text).or_else(|| duration(text).map(When::In))
}

/// La durée d’un minuteur.
pub fn delay(text: &str) -> Option<When> {
    duration(text).map(When::In)
}

/// Le nom de l’application dans « ouvre l’application Safari s’il te plaît ».
pub fn app_name(text: &str) -> Option<String> {
    let said = plain(text);
    let mut all: Vec<&str> = said.split(' ').filter(|word| !word.is_empty()).collect();
    const VERBS: [&str; 24] = [
        "ouvre", "ouvrir", "ouvres", "ouvrez", "lance", "lancer", "lances", "lancez", "demarre", "demarrer", "open", "launch", "start", "offne", "offnen", "starte", "starten",
        "abre", "abrir", "inicia", "apri", "aprire", "avvia", "avviare",
    ];
    if let Some(verb) = all.iter().position(|word| VERBS.contains(word)) {
        all.drain(..=verb);
    }
    const LEAD: [&str; 26] = [
        "moi", "l", "la", "le", "les", "application", "app", "appli", "logiciel", "programme", "the", "me", "up", "die", "der", "das", "den", "mir", "el", "una", "il", "lo", "aplicacion",
        "applicazione", "programm", "program",
    ];
    while all.first().is_some_and(|word| LEAD.contains(word)) {
        all.remove(0);
    }
    let mut name = format!("{} ", all.join(" "));
    for polite in ["s il te plait ", "s il vous plait ", "stp ", "please ", "bitte ", "por favor ", "per favore ", "merci ", "thanks ", "app ", "application ", "auf "] {
        if let Some(kept) = name.strip_suffix(polite) {
            name = kept.to_string();
        }
    }
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_duration_is_read_in_five_languages() {
        for (said, seconds) in [
            ("mets un minuteur de dix minutes", 600), ("un minuteur d’une heure et demie", 5400), ("1h30", 5400), ("90 secondes", 90), ("un quart d’heure", 900),
            ("une demi-heure", 1800), ("trois quarts d’heure", 2700), ("vingt-et-une minutes", 1260), ("quatre-vingt-dix secondes", 90), ("soixante-quinze minutes", 4500),
            ("set a timer for twenty five minutes", 1500), ("half an hour", 1800), ("an hour and a half", 5400), ("Timer für fünfundvierzig Minuten", 2700), ("eine halbe Stunde", 1800),
            ("un temporizador de treinta y cinco minutos", 2100), ("media hora", 1800), ("un timer di venticinque minuti", 1500), ("mezz'ora", 1800), ("10", 600), ("600 s", 600),
        ] {
            assert_eq!(duration(said), Some(seconds), "{said}");
        }
        assert_eq!(duration("mets un minuteur"), None);
    }

    #[test]
    fn an_hour_is_read_in_five_languages() {
        let at = |hour, minute| Some((hour, minute));
        let read = |said: &str| match when(said) {
            Some(When::Clock { hour, minute, .. }) => Some((hour, minute)),
            _ => None,
        };
        for (said, found) in [
            ("rappelle-moi à 14 h", at(14, 0)), ("à quatorze heures trente", at(14, 30)), ("à 9h05", at(9, 5)), ("à midi et demi", at(12, 30)), ("à huit heures moins le quart", at(7, 45)),
            ("à 8 heures du soir", at(20, 0)), ("remind me at 3 pm", at(15, 0)), ("erinnere mich um 14 Uhr", at(14, 0)), ("a las tres y media", at(3, 30)), ("alle 15", at(15, 0)),
            ("14:00", at(14, 0)),
        ] {
            assert_eq!(read(said), found, "{said}");
        }
        for (said, seconds) in [("rappelle-moi ça dans dix minutes", 600), ("in two hours", 7200), ("dans 1 h 30", 5400), ("5 min", 300)] {
            assert_eq!(when(said), Some(When::In(seconds)), "{said}");
        }
        assert_eq!(when("demain à 9 h"), Some(When::Clock { hour: 9, minute: 0, tomorrow: true, half: false }));
    }

    #[test]
    fn a_past_hour_is_the_next_one() {
        let now = Local.with_ymd_and_hms(2026, 12, 28, 10, 30, 0).unwrap();
        let read = |said: &str| Local.timestamp_millis_opt(when(said).unwrap().at(now).unwrap()).unwrap().format("%d %H:%M").to_string();
        assert_eq!((read("à 3 heures"), read("à 11 heures"), read("à 9 heures du matin"), read("demain à 14 h")), ("28 15:00".into(), "28 11:00".into(), "29 09:00".into(), "29 14:00".into()));
        for when in [When::In(600), When::Clock { hour: 14, minute: 5, tomorrow: true, half: false }, When::Stamp(12)] {
            assert_eq!(super::when(&when.spelled()), Some(when));
        }
    }

    #[test]
    fn a_level_and_an_app_name_are_read() {
        for (said, found) in [("mets le son à quarante pour cent", 40), ("à 40 %", 40), ("set volume to seventy percent", 70), ("à fond", 100), ("à la moitié", 50), ("auf achtzig Prozent", 80), ("al cincuenta por ciento", 50), ("al trenta", 30)] {
            assert_eq!(level(said), Some(found), "{said}");
        }
        assert_eq!(level("monte le son"), None);
        for (said, name) in [("ouvre Safari", "safari"), ("Ouvre-moi l’application Google Chrome s’il te plaît", "google chrome"), ("open the calculator app", "calculator"), ("öffne Safari bitte", "safari"), ("abre Word por favor", "word"), ("apri la calcolatrice", "calcolatrice")] {
            assert_eq!(app_name(said).as_deref(), Some(name), "{said}");
        }
        assert_eq!(app_name("ouvre"), None);
    }
}
