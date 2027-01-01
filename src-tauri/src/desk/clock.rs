//! L’heure, la date et la batterie.

use chrono::{DateTime, Datelike, Local, Timelike};

use super::Done;
use super::machine::Machine;
use crate::kernel::error::AppResult;
use crate::kernel::i18n::{locale, tr};

const DAYS: [&str; 7] = [crate::kernel::i18n::fr("lundi"), crate::kernel::i18n::fr("mardi"), crate::kernel::i18n::fr("mercredi"), crate::kernel::i18n::fr("jeudi"), crate::kernel::i18n::fr("vendredi"), crate::kernel::i18n::fr("samedi"), crate::kernel::i18n::fr("dimanche")];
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
    let (day, number, month) = (tr(DAYS[at.weekday().num_days_from_monday() as usize]), at.day(), tr(crate::kernel::text::MONTHS[at.month0() as usize]));
    match locale() {
        "en" => format!("{day}, {month} {number}"),
        "de" => format!("{day}, {number}. {month}"),
        "es" => format!("{day} {number} de {month}"),
        _ => format!("{day} {number} {month}"),
    }
}

pub(super) fn time(now: DateTime<Local>) -> Done {
    let hour = hour_of(now);
    Done::answered(tr(&crate::kernel::i18n::fr(format!("Il est {hour}"))))
}

pub(super) fn date(now: DateTime<Local>) -> Done {
    let day = day_of(now);
    Done::answered(tr(&crate::kernel::i18n::fr(format!("Nous sommes le {day}"))))
}

pub(super) fn battery(machine: &dyn Machine) -> AppResult<Done> {
    let Some(battery) = machine.battery()? else { return Ok(Done::answered(tr("Cet ordinateur n’a pas de batterie."))) };
    let level = battery.level;
    let said = if battery.charging {
        crate::kernel::i18n::fr(format!("Batterie à {level} %, en charge"))
    } else if battery.plugged {
        crate::kernel::i18n::fr(format!("Batterie à {level} %, sur secteur"))
    } else if let Some(minutes) = battery.minutes {
        let left = lasting(u64::from(minutes) * 60);
        crate::kernel::i18n::fr(format!("Batterie à {level} %, encore {left}"))
    } else {
        crate::kernel::i18n::fr(format!("Batterie à {level} %, sur batterie"))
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
