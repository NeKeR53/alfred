//! L’heure, la date et la batterie.

use chrono::{DateTime, Datelike, Local, Timelike};

use super::{Done, Machine};
use crate::error::AppResult;
use crate::i18n::{locale, tr};

const DAYS: [&str; 7] = [crate::i18n::fr("lundi"), crate::i18n::fr("mardi"), crate::i18n::fr("mercredi"), crate::i18n::fr("jeudi"), crate::i18n::fr("vendredi"), crate::i18n::fr("samedi"), crate::i18n::fr("dimanche")];
const MONTHS: [&str; 12] = [crate::i18n::fr("janvier"), crate::i18n::fr("février"), crate::i18n::fr("mars"), crate::i18n::fr("avril"), crate::i18n::fr("mai"), crate::i18n::fr("juin"), crate::i18n::fr("juillet"), crate::i18n::fr("août"), crate::i18n::fr("septembre"), crate::i18n::fr("octobre"), crate::i18n::fr("novembre"), crate::i18n::fr("décembre")];

/// « 9 h 12 », ou « 9:12 » hors du français. Ces formes courtes ne passent pas par `tr` : leur gabarit, presque sans
/// mots, traduirait n’importe quel message.
pub(super) fn hour_of(at: DateTime<Local>) -> String {
    let (hour, minute) = (at.hour(), at.minute());
    match locale() {
        "fr" => format!("{hour} h {minute:02}"),
        "de" => format!("{hour}:{minute:02} Uhr"),
        _ => format!("{hour}:{minute:02}"),
    }
}

/// « lundi 28 décembre », dans la langue en cours.
pub(super) fn day_of(at: DateTime<Local>) -> String {
    let (day, number, month) = (tr(DAYS[at.weekday().num_days_from_monday() as usize]), at.day(), tr(MONTHS[at.month0() as usize]));
    match locale() {
        "en" => format!("{day}, {month} {number}"),
        "de" => format!("{day}, {number}. {month}"),
        "es" => format!("{day} {number} de {month}"),
        _ => format!("{day} {number} {month}"),
    }
}

pub(super) fn time(now: DateTime<Local>) -> Done {
    let hour = hour_of(now);
    Done::answered(tr(&crate::i18n::fr(format!("Il est {hour}"))))
}

pub(super) fn date(now: DateTime<Local>) -> Done {
    let day = day_of(now);
    Done::answered(tr(&crate::i18n::fr(format!("Nous sommes le {day}"))))
}

pub(super) fn battery(machine: &dyn Machine) -> AppResult<Done> {
    let Some(battery) = machine.battery()? else { return Ok(Done::answered(tr("Cet ordinateur n’a pas de batterie."))) };
    let level = battery.level;
    let said = if battery.charging {
        crate::i18n::fr(format!("Batterie à {level} %, en charge"))
    } else if battery.plugged {
        crate::i18n::fr(format!("Batterie à {level} %, sur secteur"))
    } else if let Some(minutes) = battery.minutes {
        let left = lasting(u64::from(minutes) * 60);
        crate::i18n::fr(format!("Batterie à {level} %, encore {left}"))
    } else {
        crate::i18n::fr(format!("Batterie à {level} %, sur batterie"))
    };
    Ok(Done::answered(tr(&said)))
}

/// « 1 h 05 », « 10 min », « 30 s ».
pub(super) fn lasting(seconds: u64) -> String {
    let (hours, minutes, rest) = (seconds / 3600, seconds % 3600 / 60, seconds % 60);
    match (hours, minutes, rest) {
        (0, 0, rest) => format!("{rest} s"),
        (0, minutes, 0) => format!("{minutes} min"),
        (0, minutes, rest) => format!("{minutes} min {rest} s"),
        (hours, 0, _) => format!("{hours} h"),
        (hours, minutes, _) => format!("{hours} h {minutes:02}"),
    }
}
